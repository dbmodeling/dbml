import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it } from 'vitest';
import * as vscode from 'vscode';
import { encodeControlFrame, generateRoomKey, parseInviteLink } from '../../../packages/collab-protocol/src/index.js';
import { DIAGRAM_EVENT, type HostToDiagram } from '../../shared/protocol.js';
import { COLLAB_COMMAND, COLLAB_TEXT, VIEW_ID } from '../constants.js';
import { DiagramEditorStore } from '../diagramStore.js';
import { MemoryTransport, TEST_ROOM_ID, settle, welcome } from '../test/collabFakes.js';
import { Position, Uri, mockState, resetMock } from '../test/vscode-mock.js';
import { CollabManager, type CollabEditorBridge, type CollabManagerDeps, type LocalRelay } from './manager.js';

const DOC_ID = 'file:///work/schema.dbml';
const TEXT = 'Table users {\n  id int\n}\n';
const SHA256_HEX_LEN = 64;
const ROOM_KEY = generateRoomKey();
const HTTP_NO_CONTENT = 204;

class FakeBridge implements CollabEditorBridge {
  readonly posts: HostToDiagram[] = [];
  layout: unknown = { tables: { users: { x: 1, y: 2 } } };
  postToDocument(_documentId: string, message: HostToDiagram): void {
    this.posts.push(message);
  }
  readLayout(): unknown {
    return this.layout;
  }
  setLayout(_documentId: string, layout: Record<string, unknown>): void {
    this.layout = layout;
  }
  async persistLayout(): Promise<void> {}
}

interface Harness {
  manager: CollabManager;
  bridge: FakeBridge;
  transports: MemoryTransport[];
  fetches: Array<{ url: string; method: string; auth?: string; body: string; socketClosed: boolean }>;
}

function setup(deps: Partial<CollabManagerDeps> = {}, fetchStatus = 201): Harness {
  const store = new DiagramEditorStore();
  store.setActive(store.register(DOC_ID));
  mockState.textDocuments.set(DOC_ID, {
    uri: Uri.parse(DOC_ID),
    getText: () => TEXT,
    lineCount: 1,
    lineAt: () => ({ range: { end: new Position(0, 0) } }),
    positionAt: (offset: number) => new Position(0, offset),
  } as never);
  const bridge = new FakeBridge();
  const transports: MemoryTransport[] = [];
  const fetches: Array<{ url: string; method: string; auth?: string; body: string; socketClosed: boolean }> = [];
  const manager = new CollabManager(store, bridge, {
    createTransport: () => {
      const t = new MemoryTransport();
      transports.push(t);
      return t;
    },
    fetch: async (url, init) => {
      fetches.push({ url, method: init.method, auth: init.headers.Authorization, body: init.body ?? '', socketClosed: transports[0]?.closed ?? false });
      return { status: init.method === 'DELETE' ? HTTP_NO_CONTENT : fetchStatus, text: async () => 'boom' };
    },
    ...deps,
  });
  manager.register({ subscriptions: [] } as unknown as vscode.ExtensionContext);
  return { manager, bridge, transports, fetches };
}

const statusItem = () => mockState.statusItems.at(-1)!;
const run = (command: string, ...args: unknown[]) => mockState.commandHandlers.get(command)!(...args) as Promise<void>;

beforeEach(() => {
  resetMock();
  mockState.config['dbmodeling.collabDisplayName'] = { globalValue: 'Ana' };
});

describe('CollabManager (UI nativa da sala ao vivo)', () => {
  it('link inválido mostra erro e não abre sessão', async () => {
    const h = setup();
    await run(COLLAB_COMMAND.JOIN, 'isto não é um convite');
    await run(COLLAB_COMMAND.JOIN, '#room=abc&t=tok');
    // Convite sem a chave `k` (E2EE) também é recusado.
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok`);
    expect(mockState.messages.errors).toEqual([COLLAB_TEXT.INVALID_LINK, COLLAB_TEXT.INVALID_LINK, COLLAB_TEXT.INVALID_LINK]);
    expect(h.manager.current).toBeUndefined();
    expect(statusItem().text).toBe(COLLAB_TEXT.STATUS_IDLE);
  });

  it('entrar com link: status bar e árvore refletem papel e participantes; Editor não copia links', async () => {
    const h = setup();
    await run(COLLAB_COMMAND.JOIN, `http://192.168.0.10:3000/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    const t = h.transports[0];
    welcome(t, 'me', 'editor', [{ peer_id: 'desk', display_name: 'Bia', color: '#00b1ba', role: 'host' }]);
    expect(statusItem().text).toBe(COLLAB_TEXT.status('Editor', 2));
    const nodes = h.manager.getChildren();
    expect(nodes.map((n) => [n.name, n.role, n.self])).toEqual([
      ['Ana', 'editor', true],
      ['Bia', 'host', false],
    ]);
    expect(h.manager.getTreeItem(nodes[1]).contextValue).toBe('collabPeer');
    expect(h.bridge.posts.some((m) => m.type === DIAGRAM_EVENT.COLLAB_STATE)).toBe(true);

    await run(COLLAB_COMMAND.FOLLOW, nodes[1]);
    expect(h.manager.current?.following).toBe('desk');
    expect(h.manager.getTreeItem(nodes[1]).description).toContain(COLLAB_TEXT.FOLLOWING);

    await run(COLLAB_COMMAND.COPY_EDITOR_LINK);
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.NOT_HOST);

    t.deliver(encodeControlFrame({ type: 'peer_joined', peer: { peer_id: 'p3', display_name: 'Caio', color: '#4eb068', role: 'viewer' } }));
    expect(statusItem().text).toBe(COLLAB_TEXT.status('Editor', 3));

    await run(COLLAB_COMMAND.LEAVE);
    expect(h.manager.current).toBeUndefined();
    expect(statusItem().text).toBe(COLLAB_TEXT.STATUS_IDLE);
  });

  it('pede o nome na primeira vez e grava no nível do usuário', async () => {
    delete mockState.config['dbmodeling.collabDisplayName'];
    mockState.inputBoxAnswers.push('  Zé  ');
    const h = setup();
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    expect(mockState.configUpdates).toContainEqual({ key: 'dbmodeling.collabDisplayName', value: 'Zé', target: vscode.ConfigurationTarget.Global });
    expect(h.manager.current?.client.displayName).toBe('Zé');
  });

  it('hospedar via relay registra só hashes e gera links de Editor/Viewer com relay e chave', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'wss://relay.example.com/ws/room' };
    const h = setup();
    await run(COLLAB_COMMAND.HOST_RELAY);
    expect(h.fetches[0].url).toBe('https://relay.example.com/api/relay/rooms');
    const body = JSON.parse(h.fetches[0].body);
    for (const k of ['host_token_hash', 'editor_token_hash', 'viewer_token_hash']) expect(body[k]).toHaveLength(SHA256_HEX_LEN);

    await run(COLLAB_COMMAND.COPY_EDITOR_LINK);
    const editor = parseInviteLink(mockState.clipboardText)!;
    await run(COLLAB_COMMAND.COPY_VIEWER_LINK);
    const viewer = parseInviteLink(mockState.clipboardText)!;
    expect(editor.roomId).toBe(body.room_id);
    expect(editor.relay).toBe('wss://relay.example.com/ws/room');
    expect(editor.key).toBeTruthy();
    expect(editor.token).not.toBe(viewer.token);
    expect(JSON.stringify(body)).not.toContain(editor.token);

    welcome(h.transports[0], 'me', 'host');
    expect(statusItem().text).toBe(COLLAB_TEXT.status('Host', 1));
    expect(h.manager.suppressSidecarWrite(DOC_ID)).toBe(false);
  });

  it('relay recusou: erro com o status e nenhuma sessão', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'https://relay.example.com' };
    const h = setup({}, 429);
    await run(COLLAB_COMMAND.HOST_RELAY);
    expect(mockState.messages.errors[0]).toBe(COLLAB_TEXT.relayFailed('HTTP 429 — boom'));
    expect(h.manager.current).toBeUndefined();
  });

  it('hospedar na rede local: sobe o relay, registra por loopback e convida pelo IP da LAN', async () => {
    let stopped = 0;
    const relay: LocalRelay = { port: 41234, lanHost: '192.168.1.7', stop: () => void (stopped += 1) };
    const h = setup({ launchRelay: async () => relay, resolveCliPath: async () => 'dbml' });
    await run(COLLAB_COMMAND.HOST_LAN);
    expect(h.fetches[0].url).toBe('http://127.0.0.1:41234/api/relay/rooms');
    await run(COLLAB_COMMAND.COPY_EDITOR_LINK);
    const link = parseInviteLink(mockState.clipboardText)!;
    expect(link.baseUrl).toBe('http://192.168.1.7:41234');
    expect(link.relay).toBeUndefined();
    await run(COLLAB_COMMAND.LEAVE);
    expect(stopped).toBe(1);
  });

  it('Host via relay encerra a sala no relay (DELETE com Bearer) antes de fechar o socket', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'https://relay.example.com' };
    const h = setup();
    await run(COLLAB_COMMAND.HOST_RELAY);
    const roomId = JSON.parse(h.fetches[0].body).room_id;
    const t = h.transports[0];
    welcome(t, 'me', 'host');
    await run(COLLAB_COMMAND.LEAVE);
    const del = h.fetches.find((f) => f.method === 'DELETE')!;
    expect(del.url).toBe(`https://relay.example.com/api/relay/rooms/${encodeURIComponent(roomId)}`);
    expect(del.auth).toMatch(/^Bearer [0-9a-f]{32}$/);
    // O DELETE sai ANTES do socket fechar (os peers recebem RoomClosed do relay).
    expect(del.socketClosed).toBe(false);
    expect(t.closed).toBe(true);
    expect(h.manager.current).toBeUndefined();
  });

  it('quem entra (não-Host) não chama DELETE ao sair', async () => {
    const h = setup();
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    await run(COLLAB_COMMAND.LEAVE);
    expect(h.fetches.filter((f) => f.method === 'DELETE')).toEqual([]);
  });

  it('relay LAN que morre depois da porta encerra a sessão com aviso', async () => {
    let exit: () => void = () => undefined;
    const relay: LocalRelay = { port: 41234, lanHost: '192.168.1.7', stop: () => undefined, onExit: (l) => void (exit = l) };
    const h = setup({ launchRelay: async () => relay, resolveCliPath: async () => 'dbml' });
    await run(COLLAB_COMMAND.HOST_LAN);
    expect(h.manager.current).toBeDefined();
    exit();
    expect(h.manager.current).toBeUndefined();
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.RELAY_LAN_EXITED);
  });

  it('Host fecha o último diagrama: avisa e "Encerrar sala" encerra; com outro diagrama aberto não avisa', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'https://relay.example.com' };
    const h = setup();
    await run(COLLAB_COMMAND.HOST_RELAY);
    h.manager.onEditorClosed(DOC_ID, 1);
    expect(mockState.messages.warnings).toEqual([]);
    mockState.warningAnswers.push(COLLAB_TEXT.BUTTON_STOP);
    h.manager.onEditorClosed(DOC_ID, 0);
    await settle();
    expect(mockState.messages.warnings[0].message).toBe(COLLAB_TEXT.HOST_EDITOR_CLOSED);
    expect(h.manager.current).toBeUndefined();
    expect(h.fetches.some((f) => f.method === 'DELETE')).toBe(true);
  });

  it('sem CLI (host web), hospedar na rede local avisa que não está disponível', async () => {
    setup();
    await run(COLLAB_COMMAND.HOST_LAN);
    expect(mockState.messages.errors).toEqual([COLLAB_TEXT.LAN_UNAVAILABLE]);
  });

  it('não-Host não grava sidecar no disco (só o Host grava)', async () => {
    const h = setup();
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    expect(h.manager.suppressSidecarWrite(DOC_ID)).toBe(true);
    expect(h.manager.suppressSidecarWrite('file:///outro.dbml')).toBe(false);
    await settle();
  });
});

describe('manifesto da sala ao vivo', () => {
  const read = (file: string) => JSON.parse(readFileSync(fileURLToPath(new URL(`../../${file}`, import.meta.url)), 'utf-8'));
  const manifest = read('package.json');

  it('todo comando da sala está no manifesto com título traduzido', () => {
    const nlsPt = read('package.nls.pt-br.json');
    for (const id of Object.values(COLLAB_COMMAND)) {
      const command = manifest.contributes.commands.find((c: { command: string }) => c.command === id);
      expect(command, id).toBeDefined();
      expect(nlsPt[String(command.title).replace(/%/g, '')], id).toBeTruthy();
    }
  });

  it('view Participantes no container DB Modeling, com Seguir inline em cada participante', () => {
    const views: Array<{ id: string }> = manifest.contributes.views['dbmodeling-sidebar'];
    expect(views.map((v) => v.id)).toContain(VIEW_ID.PARTICIPANTS);
    const inline = manifest.contributes.menus['view/item/context'].find((m: { command: string }) => m.command === COLLAB_COMMAND.FOLLOW);
    expect(inline.when).toContain('viewItem == collabPeer');
    expect(inline.group).toMatch(/^inline/);
  });
});
