import { afterEach, describe, expect, it } from 'vitest';
import {
  COLLAB_CLOSE_CODE,
  CollabCipher,
  CollabClient,
  encodeControlFrame,
  generateRoomKey,
} from '../../../packages/collab-protocol/src/index.js';
import { COLLAB_TEXT } from '../constants.js';
import { FakeSessionUi, TEST_ROOM_ID, memoryPair, settle, welcome, type MemoryTransport } from '../test/collabFakes.js';
import { CollabSession, NOTICE_KIND, closedNotice } from './session.js';

const HOST_TEXT = 'Table users {\n  id int [pk]\n}\n';
const cleanup: Array<() => void> = [];
afterEach(() => {
  for (const fn of cleanup.splice(0)) fn();
});

function session(transport: MemoryTransport, ui: FakeSessionUi, mode: 'host' | 'joiner', cipher: CollabCipher | null = null): CollabSession {
  const s = new CollabSession({ documentId: 'file:///a.dbml', mode, roomId: TEST_ROOM_ID, transport, cipher, displayName: 'VS Code' }, ui);
  ui.document.listener = () => s.handleDocumentChange();
  cleanup.push(() => s.dispose());
  return s;
}

/** Peer que se comporta como o Desktop/CLI: `CollabClient` puro, sem VS Code. */
function desktopPeer(transport: MemoryTransport, cipher: CollabCipher | null = null): CollabClient {
  const client = new CollabClient({ roomId: TEST_ROOM_ID, transport, cipher });
  cleanup.push(() => client.destroy());
  return client;
}

describe('CollabSession (extension host)', () => {
  it('VS Code entra numa sala do Desktop: hidrata texto e layout, sem gravar sidecar', async () => {
    const key = generateRoomKey();
    const [tDesk, tCode] = memoryPair();
    const desk = desktopPeer(tDesk, CollabCipher.fromBase64Url(key));
    desk.seedInitial(HOST_TEXT, { tables: { users: { x: 40, y: 80 } } });
    welcome(tDesk, 'desk', 'host');

    const ui = new FakeSessionUi('conteúdo local antigo', { viewport: { zoom: 1, pan_x: 0, pan_y: 0 } });
    const code = session(tCode, ui, 'joiner', CollabCipher.fromBase64Url(key));
    welcome(tCode, 'code', 'editor');
    await settle();
    await code.text.idle();

    expect(ui.document.text).toBe(HOST_TEXT);
    expect(ui.applied.at(-1)).toEqual({ users: { x: 40, y: 80 } });
    expect(ui.layout).toMatchObject({ tables: { users: { x: 40, y: 80 } }, viewport: { zoom: 1 } });
    expect(ui.persisted).toEqual([]);

    // Digitação no VS Code chega ao Desktop; arraste no Desktop chega ao VS Code.
    ui.document.type(HOST_TEXT.length, HOST_TEXT.length, 'Table posts {}\n');
    desk.setTablePos('users', 100, 200);
    await settle();
    expect(desk.dbmlText.toString()).toBe(`${HOST_TEXT}Table posts {}\n`);
    expect(ui.applied.at(-1)).toEqual({ users: { x: 100, y: 200 } });
  });

  it('VS Code hospeda: semeia do documento/sidecar, publica arrastes locais e grava o sidecar remoto (debounce)', async () => {
    const [tCode, tDesk] = memoryPair();
    const ui = new FakeSessionUi(HOST_TEXT, { tables: { users: { x: 1, y: 2 } } });
    const code = session(tCode, ui, 'host');
    welcome(tCode, 'code', 'host');
    const desk = desktopPeer(tDesk);
    welcome(tDesk, 'desk', 'editor');
    await settle();

    expect(desk.dbmlText.toString()).toBe(HOST_TEXT);
    expect(desk.exportLayout().tables).toEqual({ users: { x: 1, y: 2 } });

    code.onLocalLayout({ tables: { users: { x: 300, y: 400 }, posts: { x: 9, y: 9 } } }, ['users']);
    await settle();
    expect(desk.exportLayout().tables).toEqual({ users: { x: 300, y: 400 } });

    desk.setTablePos('posts', 50, 60);
    await settle(500);
    expect(ui.persisted.length).toBeGreaterThan(0);
    expect(ui.persisted.at(-1)).toMatchObject({ tables: { users: { x: 300, y: 400 }, posts: { x: 50, y: 60 } } });
  });

  it('cor de tabela/grupo e collapse locais vão para a sala; layout defasado não reverte cores remotas', async () => {
    const [tCode, tDesk] = memoryPair();
    const ui = new FakeSessionUi(HOST_TEXT, { tables: { users: { x: 1, y: 2 } } });
    const code = session(tCode, ui, 'host');
    welcome(tCode, 'code', 'host');
    const desk = desktopPeer(tDesk);
    welcome(tDesk, 'desk', 'editor');
    await settle();

    code.onLocalLayout(
      { tables: { users: { x: 1, y: 2 } }, colors: { users: '#ff0000' }, groups: { core: { color: '#00ff00', collapsed: true } } },
      []
    );
    await settle();
    expect(desk.exportLayout().colors).toEqual({ users: '#ff0000' });
    expect(desk.exportLayout().groups).toEqual({ core: { color: '#00ff00', collapsed: true } });

    // Remoto muda a cor; o próximo save do webview (ainda com a cor antiga) não a reverte.
    desk.setTableColor('users', '#0000ff');
    await settle();
    expect(code.client.exportLayout().colors).toEqual({ users: '#0000ff' });
    code.onLocalLayout(
      { tables: { users: { x: 1, y: 2 } }, colors: { users: '#ff0000' }, groups: { core: { color: '#00ff00', collapsed: true } } },
      []
    );
    await settle();
    expect(desk.exportLayout().colors).toEqual({ users: '#0000ff' });

    // Remover a cor localmente remove na sala.
    code.onLocalLayout({ tables: { users: { x: 1, y: 2 } }, groups: { core: { color: '#00ff00' } } }, []);
    await settle();
    expect(desk.exportLayout().colors).toEqual({});
    // expandir remove a chave na sala (ticket 03 da #196): `collapsed: false` nunca aparece
    expect(desk.exportLayout().groups.core).toEqual({ color: '#00ff00' });
  });

  it('CRLF: Host semeia a sala com LF mesmo com o documento em CRLF', async () => {
    const [tCode, tDesk] = memoryPair();
    const ui = new FakeSessionUi('Table a {\r\n  id int\r\n}\r\n');
    session(tCode, ui, 'host');
    welcome(tCode, 'code', 'host');
    const desk = desktopPeer(tDesk);
    welcome(tDesk, 'desk', 'editor');
    await settle();
    expect(desk.dbmlText.toString()).toBe('Table a {\n  id int\n}\n');
  });

  it('mensagem do fechamento terminal é escolhida pelo código', () => {
    expect(closedNotice(COLLAB_CLOSE_CODE.UNAUTHORIZED).text).toBe(COLLAB_TEXT.UNAUTHORIZED);
    expect(closedNotice(COLLAB_CLOSE_CODE.ROOM_FULL).text).toBe(COLLAB_TEXT.ROOM_FULL);
    expect(closedNotice(COLLAB_CLOSE_CODE.ROOM_CLOSED).text).toBe(COLLAB_TEXT.ROOM_CLOSED);
    expect(closedNotice(undefined).text).toBe(COLLAB_TEXT.CONNECTION_LOST);
  });

  it('Viewer: edição local é desfeita e avisa "Somente leitura (Viewer)"', async () => {
    const [tDesk, tCode] = memoryPair();
    const desk = desktopPeer(tDesk);
    desk.seedInitial(HOST_TEXT);
    welcome(tDesk, 'desk', 'host');
    const ui = new FakeSessionUi('');
    const code = session(tCode, ui, 'joiner');
    welcome(tCode, 'code', 'viewer');
    await settle();
    await code.text.idle();
    expect(code.readOnly).toBe(true);
    expect(ui.lastState?.readOnly).toBe(true);

    ui.document.type(0, 0, 'hack ');
    await code.text.idle();
    expect(ui.document.text).toBe(HOST_TEXT);
    expect(desk.dbmlText.toString()).toBe(HOST_TEXT);
    expect(ui.notices).toContainEqual({ kind: NOTICE_KIND.WARNING, text: COLLAB_TEXT.READ_ONLY });
  });

  it('peers e presença chegam ao webview; Seguir é limpo quando o peer sai', async () => {
    const [tCode, tDesk] = memoryPair();
    const ui = new FakeSessionUi(HOST_TEXT);
    const code = session(tCode, ui, 'host');
    welcome(tCode, 'code', 'host', [{ peer_id: 'desk', display_name: 'Ana', color: '#00b1ba', role: 'editor' }]);
    const desk = desktopPeer(tDesk);
    welcome(tDesk, 'desk', 'editor');
    desk.displayName = 'Ana';
    desk.updateLocalAwareness({ cursor: { x: 12, y: 34 }, selected_table: 'users', viewport: { pan_x: 5, pan_y: 6, zoom: 2 } });
    await settle();

    const peer = ui.lastState?.peers.find((p) => p.id === 'desk');
    expect(peer).toMatchObject({ name: 'Ana', cursor: { x: 12, y: 34 }, selected: 'users', viewport: { pan_x: 5, pan_y: 6, zoom: 2 } });

    code.setFollowing('desk');
    expect(ui.lastState?.following).toBe('desk');
    tCode.deliver(encodeControlFrame({ type: 'peer_left', peer_id: 'desk' }));
    expect(code.following).toBeNull();
    expect(ui.lastState?.following).toBeNull();
  });

  it('RoomClosed encerra a sessão sem reconectar e avisa', async () => {
    const [tCode] = memoryPair();
    const ui = new FakeSessionUi('');
    let disposed = 0;
    const code = new CollabSession(
      { documentId: 'd', mode: 'joiner', roomId: TEST_ROOM_ID, transport: tCode, cipher: null, displayName: 'x', onDisposed: () => void (disposed += 1) },
      ui
    );
    tCode.deliver(encodeControlFrame({ type: 'room_closed', reason: 'bye' }));
    expect(code.isDisposed).toBe(true);
    expect(disposed).toBe(1);
    expect(ui.notices).toContainEqual({ kind: NOTICE_KIND.INFO, text: COLLAB_TEXT.ROOM_CLOSED });
    expect(ui.lastState).toMatchObject({ active: false, peers: [] });
  });
});
