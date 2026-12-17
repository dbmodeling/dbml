// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { encodeControlFrame } from '../../collab-protocol/src/index';
import { COLLAB_LABEL, COLLAB_ROOM_ORIGIN, COLLAB_ROUTES } from '../src/constants';
import { loadPrefs } from '../src/workbench/prefs-store';
import { CollabController } from '../src/workbench/collab-controller';

/** #261: com `dbml run --share` a sala já existe no servidor; a aba do dono entra nela como Host. */

const ROOM_KEY = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
const HOST_TOKEN = 'h'.repeat(32);
const ROOM_ID = 'room-share';
const SOURCE = 'Table users { id int }';

class FakeSocket {
  static instances: FakeSocket[] = [];
  binaryType = '';
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: ((ev: { code: number; reason?: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }
  send(): void {}
  close(): void {}
}

function setup() {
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
    chrome: { toast: vi.fn(), renderIslands: vi.fn(), renderStatus: vi.fn() },
    editor: { syncEditorValue: vi.fn() },
    doc: { reanalyze: vi.fn() },
    render: { renderAll: vi.fn(), scheduleRender: vi.fn() },
    prefsStore: { savePrefs: vi.fn() },
  };
  return { controller: new CollabController(ctx as never), surface };
}

function stubStatus(body: unknown, status = 200) {
  const fetchMock = vi.fn(async () => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

const ACTIVE_STATUS = {
  active: true,
  peer_count: 1,
  room: {
    room_id: ROOM_ID,
    editor_url: '',
    viewer_url: '',
    host_token: HOST_TOKEN,
    key: ROOM_KEY,
    p2p: false,
    origin: COLLAB_ROOM_ORIGIN.SHARE,
  },
};

/** Sala aberta pela paleta de outra aba (`POST /api/room/start`). */
const UI_STATUS = { ...ACTIVE_STATUS, room: { ...ACTIVE_STATUS.room, origin: COLLAB_ROOM_ORIGIN.UI } };

function welcomeFrame(): Uint8Array {
  return encodeControlFrame({
    type: 'welcome',
    peer_id: 'peer-1',
    role: 'host',
    color: '#589aed',
    room_id: ROOM_ID,
    peers: [],
    host_connected: true,
  });
}

describe('aba do dono com --share (#261)', () => {
  beforeEach(() => {
    FakeSocket.instances = [];
    vi.stubGlobal('WebSocket', FakeSocket);
    localStorage.clear();
  });
  afterEach(() => vi.unstubAllGlobals());

  it('sala já aberta pelo terminal: a aba entra como Host e mostra a barra da sala', async () => {
    const fetchMock = stubStatus(ACTIVE_STATUS);
    const { controller, surface } = setup();
    expect(await controller.adoptSharedRoom()).toBe(true);
    expect(fetchMock.mock.calls[0]?.[0]).toBe(COLLAB_ROUTES.API_ROOM_STATUS);
    expect(controller.isActive()).toBe(true);
    expect(controller.isViewer()).toBe(false);
    expect(FakeSocket.instances).toHaveLength(1);
    expect(FakeSocket.instances[0]?.url).toContain(ROOM_ID);

    const sock = FakeSocket.instances[0]!;
    sock.readyState = 1;
    sock.onmessage?.({ data: welcomeFrame().buffer });
    await new Promise((r) => setTimeout(r, 0));
    expect(surface.querySelector('.collab-role')?.textContent).toBe(COLLAB_LABEL.HOST);
    controller.leaveRoom();
  });

  it('sem sala ativa no servidor: nada muda', async () => {
    stubStatus({ active: false, peer_count: 0 });
    const { controller } = setup();
    expect(await controller.adoptSharedRoom()).toBe(false);
    expect(controller.isActive()).toBe(false);
    expect(FakeSocket.instances).toHaveLength(0);
  });

  it('sem servidor de sala (status falha ou rede cai): ignora em silêncio', async () => {
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('network');
    });
    const { controller } = setup();
    expect(await controller.adoptSharedRoom()).toBe(false);
    expect(controller.isActive()).toBe(false);
  });

  it('consulta uma única vez e não abre segunda conexão', async () => {
    const fetchMock = stubStatus(ACTIVE_STATUS);
    const { controller } = setup();
    expect(await controller.adoptSharedRoom()).toBe(true);
    expect(await controller.adoptSharedRoom()).toBe(false);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(FakeSocket.instances).toHaveLength(1);
    controller.leaveRoom();
  });

  it('sala aberta por outra aba (origem ui): a aba nova não vira segundo Host', async () => {
    stubStatus(UI_STATUS);
    const { controller } = setup();
    expect(await controller.adoptSharedRoom()).toBe(false);
    expect(controller.isActive()).toBe(false);
    expect(FakeSocket.instances).toHaveLength(0);
  });

  it('servidor antigo sem o campo origin: não adota (só o --share declarado é adotado)', async () => {
    const { origin: _origin, ...semOrigem } = ACTIVE_STATUS.room;
    stubStatus({ ...ACTIVE_STATUS, room: semOrigem });
    const { controller } = setup();
    expect(await controller.adoptSharedRoom()).toBe(false);
    expect(FakeSocket.instances).toHaveLength(0);
  });
});
