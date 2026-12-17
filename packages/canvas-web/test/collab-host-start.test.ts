// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { encodeControlFrame } from '../../collab-protocol/src/index';
import {
  COLLAB_DIRECT_ROUTES,
  COLLAB_HOST_MODE,
  COLLAB_HTTP,
  COLLAB_LABEL,
  COLLAB_MSG,
  COLLAB_ROUTES,
  COLLAB_UI,
  ID_COLLAB_POPOVER,
  ID_COLLAB_RELAY_SECRET_INPUT,
} from '../src/constants';
import { loadPrefs } from '../src/workbench/prefs-store';
import { CollabController } from '../src/workbench/collab-controller';

const ROOM_KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
const HOST_TOKEN = 'h'.repeat(32);
const SOURCE = 'Table new_table { id int }';

class FakeSocket {
  static instances: FakeSocket[] = [];
  binaryType = '';
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  readonly sent: Uint8Array[] = [];
  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }
  send(data: Uint8Array): void {
    this.sent.push(data);
  }
  close(): void {}
}

function setup() {
  const toasts: string[] = [];
  const surface = document.createElement('div');
  const state = {
    source: SOURCE,
    hostSource: SOURCE,
    positions: {},
    extraLayout: {},
    els: { surface } as Record<string, HTMLElement>,
    prefs: loadPrefs(),
    pan: { x: 0, y: 0 },
    zoom: 1,
    selection: [] as string[],
    drag: null,
  };
  const ctx = {
    state,
    chrome: { toast: (m: string) => toasts.push(m), renderIslands: vi.fn(), renderStatus: vi.fn() },
    editor: { syncEditorValue: vi.fn() },
    doc: { reanalyze: vi.fn() },
    render: { renderAll: vi.fn(), scheduleRender: vi.fn() },
    prefsStore: { savePrefs: vi.fn() },
  };
  const controller = new CollabController(ctx as never);
  type Internals = { hostMode: string; client: { hasWelcome(): boolean; role: string } | null };
  return { controller, state, toasts, surface, ctx, internals: controller as unknown as Internals };
}

function stubStartFetch(directRoute = false) {
  vi.stubGlobal('fetch', async (url: string) => {
    if (url === COLLAB_ROUTES.API_ROOM_STOP) return new Response('{}', { status: 200 });
    if (url === COLLAB_DIRECT_ROUTES.INVITE) {
      return new Response(JSON.stringify({ link: 'x', upgrade_id: 'u', role: 'editor', expires_in_ms: 1 }), { status: 200 });
    }
    return new Response(
      JSON.stringify({
        room_id: 'room1',
        editor_url: '',
        viewer_url: '',
        host_token: HOST_TOKEN,
        key: ROOM_KEY,
        ...(directRoute ? { host_key: ROOM_KEY } : {}),
      }),
      { status: 200 },
    );
  });
}

function welcomeFrame(role: 'host' | 'editor' | 'viewer'): Uint8Array {
  return encodeControlFrame({
    type: 'welcome',
    peer_id: 'peer-1',
    role,
    color: '#589aed',
    room_id: 'room1',
    peers: [],
    host_connected: true,
  });
}

async function flush(): Promise<void> {
  await new Promise((r) => setTimeout(r, 0));
}

describe('anfitrião da sala ao vivo (#240)', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
    localStorage.clear();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it('startRoom sem Welcome: anfitrião não é Viewer e a edição local não é bloqueada', async () => {
    stubStartFetch();
    const { controller, internals, toasts } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    expect(FakeSocket.instances).toHaveLength(1); // o WebSocket abriu mas o `welcome` nunca chega
    expect(controller.isActive()).toBe(true);
    expect(controller.isViewer()).toBe(false);
    expect(controller.blockViewerEdit()).toBe(false);
    expect(toasts).not.toContain(COLLAB_MSG.VIEWER_READ_ONLY);
    controller.leaveRoom();
  });

  it('enquanto o Welcome não chega a barra mostra "Conectando à sala…" e não "Somente leitura"', async () => {
    stubStartFetch();
    const { controller, internals, surface } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    const bar = surface.querySelector('.collab-role')?.textContent;
    expect(bar).toBe(COLLAB_LABEL.CONNECTING);
    expect(bar).not.toBe(COLLAB_LABEL.VIEW_ONLY);
    controller.leaveRoom();
  });

  it('com o Welcome de host a barra passa a mostrar Host', async () => {
    stubStartFetch();
    const { controller, internals, surface } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    const sock = FakeSocket.instances[0];
    sock.readyState = 1;
    sock.onmessage?.({ data: welcomeFrame('host').buffer });
    await flush();
    expect(internals.client?.hasWelcome()).toBe(true);
    expect(surface.querySelector('.collab-role')?.textContent).toBe(COLLAB_LABEL.HOST);
    controller.leaveRoom();
  });

  it('o Welcome do servidor continua mandando: papel viewer vira somente leitura', async () => {
    stubStartFetch();
    const { controller, internals } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    const sock = FakeSocket.instances[0];
    sock.readyState = 1;
    sock.onmessage?.({ data: welcomeFrame('viewer').buffer });
    await flush();
    expect(controller.isViewer()).toBe(true);
    controller.leaveRoom();
  });

  it('convidado por link continua Viewer até o Welcome (sem permissão presumida)', async () => {
    const { controller, internals } = setup();
    const key = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
    await controller.joinFromLink(`http://127.0.0.1:3000/#room=r1&t=${'a'.repeat(32)}&k=${key}`);
    expect(internals.client?.role).toBe('viewer');
    expect(controller.isViewer()).toBe(true);
    controller.leaveRoom();
  });

  it('sem Welcome dentro do prazo: avisa, encerra a sala no servidor e volta ao modo local', async () => {
    stubStartFetch();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] });
    const { controller, internals, toasts } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    expect(controller.isActive()).toBe(true);
    await vi.advanceTimersByTimeAsync(COLLAB_UI.CONNECT_TIMEOUT_MS + 1);
    expect(toasts).toContain(COLLAB_MSG.CONNECT_TIMEOUT);
    expect(controller.isActive()).toBe(false);
  });

  it('com o Welcome a tempo o prazo não derruba a sala', async () => {
    stubStartFetch();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] });
    const { controller, internals, toasts } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    const sock = FakeSocket.instances[0];
    sock.readyState = 1;
    sock.onmessage?.({ data: welcomeFrame('host').buffer });
    vi.advanceTimersByTime(COLLAB_UI.CONNECT_TIMEOUT_MS + 1);
    expect(toasts).not.toContain(COLLAB_MSG.CONNECT_TIMEOUT);
    expect(controller.isActive()).toBe(true);
    controller.leaveRoom();
  });

  it('edição local do Host antes do Welcome é preservada e reconciliada após SyncStep2 (#240)', async () => {
    stubStartFetch();
    const { controller, internals, state } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();

    // Host edita antes do Welcome chegar
    const edited = `${SOURCE}\nTable orders { id int }`;
    state.source = edited;
    controller.notifyLocalSourceChange(edited);

    const sock = FakeSocket.instances[0];
    sock.readyState = 1;
    sock.onmessage?.({ data: welcomeFrame('host').buffer });
    await flush();

    // Servidor envia SyncStep2 com o texto antigo (antes da edição do Host)
    const client = (
      internals as unknown as {
        client: { doc: { transact(fn: () => void, origin: string): void }; dbmlText: { insert(i: number, s: string): void; toString(): string } };
      }
    ).client;
    client.doc.transact(() => {
      client.dbmlText.insert(0, SOURCE);
    }, 'remote');
    await flush();

    // Edição do Host não foi sobrescrita pelo texto antigo do servidor nem duplicada
    expect(state.source).toBe(edited);
    expect(client.dbmlText.toString()).toBe(edited);
    controller.leaveRoom();
  });

  it('stopRoom desconecta sincronamente antes do fetch, sem derrubar nova sala iniciada em seguida', async () => {
    let resolveStop!: () => void;
    vi.stubGlobal('fetch', async (url: string) => {
      if (url === COLLAB_ROUTES.API_ROOM_STOP) {
        await new Promise<void>((r) => { resolveStop = r; });
        return new Response('{}', { status: 200 });
      }
      return new Response(
        JSON.stringify({
          room_id: 'room1',
          editor_url: '',
          viewer_url: '',
          host_token: HOST_TOKEN,
          key: ROOM_KEY,
        }),
        { status: 200 },
      );
    });
    const { controller, internals } = setup();
    internals.hostMode = COLLAB_HOST_MODE.LOCAL;
    await controller.startRoom();
    const stopPromise = controller.stopRoom();
    // Já desconectou antes da resposta HTTP de /api/room/stop
    expect(controller.isActive()).toBe(false);
    // Nova sala iniciada enquanto o stop anterior ainda está em voo
    await controller.startRoom();
    expect(controller.isActive()).toBe(true);
    resolveStop();
    await stopPromise;
    // A resolução tardia do stop anterior não derruba a nova sala
    expect(controller.isActive()).toBe(true);
    controller.leaveRoom();
  });
});

describe('sala P2P direta não apaga o diagrama do anfitrião (#241)', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
    localStorage.clear();
  });
  afterEach(() => vi.unstubAllGlobals());

  it('iniciar a sala mantém o texto e não re-renderiza com o documento vazio', async () => {
    stubStartFetch(true);
    const { controller, internals, state, ctx } = setup();
    internals.hostMode = COLLAB_HOST_MODE.P2P_DIRECT;
    await controller.startRoom();
    expect(controller.isActive()).toBe(true);
    expect(state.source).toBe(SOURCE);
    expect(state.hostSource).toBe(SOURCE);
    expect(ctx.render.renderAll).not.toHaveBeenCalled();
    expect(controller.isViewer()).toBe(false);
    controller.leaveRoom();
  });

  it('defesa: hidratação com texto vazio não apaga o diagrama não vazio do Host', () => {
    const { controller, internals, state } = setup();
    const empty = { role: 'host', dbmlText: { toString: () => '' }, destroy: () => undefined, closeInfo: () => null, canEdit: () => true, getPeers: () => [], isHydrated: () => true };
    (internals as unknown as { client: unknown }).client = empty;
    (controller as unknown as { handleHydrated(): void }).handleHydrated();
    expect(state.source).toBe(SOURCE);
  });

  it('um convidado que hidrata com sala vazia continua adotando o texto da sala', () => {
    const { controller, internals, state } = setup();
    const empty = { role: 'editor', dbmlText: { toString: () => '' }, destroy: () => undefined, closeInfo: () => null, canEdit: () => true, getPeers: () => [], isHydrated: () => true };
    (internals as unknown as { client: unknown }).client = empty;
    (controller as unknown as { handleHydrated(): void }).handleHydrated();
    expect(state.source).toBe('');
  });
});

describe('relay externo que recusa o registro da sala (#259)', () => {
  const RELAY_ERROR = '127.0.0.1:3400: connection refused';

  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
    localStorage.clear();
  });
  afterEach(() => vi.unstubAllGlobals());

  function stubRelayFailure() {
    vi.stubGlobal('fetch', async () => new Response(RELAY_ERROR, { status: COLLAB_HTTP.STATUS_BAD_GATEWAY }));
  }

  it('mostra o erro do relay no painel e não abre a sala', async () => {
    stubRelayFailure();
    const { controller, internals, surface } = setup();
    internals.hostMode = COLLAB_HOST_MODE.RELAY;
    await controller.startRoom();
    const panel = surface.querySelector(`#${ID_COLLAB_POPOVER}`)?.textContent ?? '';
    expect(panel).toContain(RELAY_ERROR);
    expect(panel).not.toContain('Aguardando participantes');
    expect(controller.isActive()).toBe(false);
    expect(FakeSocket.instances).toHaveLength(0);
  });

  it('trocar o modo limpa a mensagem de erro', async () => {
    stubRelayFailure();
    const { controller, internals, surface } = setup();
    internals.hostMode = COLLAB_HOST_MODE.RELAY;
    await controller.startRoom();
    const mode = surface.querySelector<HTMLElement>(`[data-collab-mode="${COLLAB_HOST_MODE.LOCAL}"]`);
    mode?.click();
    expect(surface.querySelector(`#${ID_COLLAB_POPOVER}`)?.textContent ?? '').not.toContain(RELAY_ERROR);
  });
});

describe('segredo do relay no painel do anfitrião (#259)', () => {
  const RELAY = 'wss://relay.exemplo.com';
  const SECRET = 's3gredo-do-relay';

  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
    localStorage.clear();
  });
  afterEach(() => vi.unstubAllGlobals());

  function captureStartBody() {
    const bodies: Record<string, unknown>[] = [];
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
      if (url === COLLAB_ROUTES.API_ROOM_START) bodies.push(JSON.parse(String(init?.body)));
      return new Response(
        JSON.stringify({ room_id: 'room1', editor_url: '', viewer_url: '', host_token: HOST_TOKEN, key: ROOM_KEY }),
        { status: 200 },
      );
    });
    return bodies;
  }

  function openPopover(controller: CollabController, mode: string) {
    const internals = controller as unknown as { hostMode: string; relayUrl: string; popoverOpen: boolean; renderPopover(): void };
    internals.hostMode = mode;
    internals.relayUrl = RELAY;
    internals.popoverOpen = true;
    internals.renderPopover();
  }

  it('modo relay: campo opcional de segredo vai como relay_secret e nunca para o localStorage', async () => {
    const bodies = captureStartBody();
    const { controller, surface } = setup();
    openPopover(controller, COLLAB_HOST_MODE.RELAY);
    const input = surface.querySelector<HTMLInputElement>(`#${ID_COLLAB_RELAY_SECRET_INPUT}`)!;
    expect(input).not.toBeNull();
    expect(input.type).toBe('password');
    input.value = ` ${SECRET} `;
    input.dispatchEvent(new Event('input'));
    await controller.startRoom();
    expect(bodies[0]?.['relay']).toBe(RELAY);
    expect(bodies[0]?.['relay_secret']).toBe(SECRET);
    const guardado = JSON.stringify(Object.entries(localStorage));
    expect(guardado).not.toContain(SECRET);
    controller.leaveRoom();
  });

  it('sem segredo digitado o corpo não leva relay_secret', async () => {
    const bodies = captureStartBody();
    const { controller, surface } = setup();
    openPopover(controller, COLLAB_HOST_MODE.RELAY);
    await controller.startRoom();
    expect(bodies[0]).not.toHaveProperty('relay_secret');
    controller.leaveRoom();
  });

  it('modo rede local não mostra o campo nem envia segredo', async () => {
    const bodies = captureStartBody();
    const { controller, surface } = setup();
    openPopover(controller, COLLAB_HOST_MODE.LOCAL);
    expect(surface.querySelector(`#${ID_COLLAB_RELAY_SECRET_INPUT}`)).toBeNull();
    await controller.startRoom();
    expect(bodies[0]).not.toHaveProperty('relay_secret');
    controller.leaveRoom();
  });
});
