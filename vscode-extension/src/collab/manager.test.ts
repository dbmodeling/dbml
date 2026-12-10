import { createECDH } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { beforeEach, describe, expect, it } from 'vitest';
import * as vscode from 'vscode';
import { encodeControlFrame, generateRoomKey, parseInviteLink } from '../../../packages/collab-protocol/src/index.js';
import { DIAGRAM_EVENT, type HostToDiagram } from '../../shared/protocol.js';
import { COLLAB_COMMAND, COLLAB_SETTING, COLLAB_TEXT, VIEW_ID } from '../constants.js';
import { COLLAB_RTC } from '../../../packages/collab-protocol/src/index.js';
import { DiagramEditorStore } from '../diagramStore.js';
import { FakeRtcEdge, MemoryTransport, TEST_ROOM_ID, settle, welcome } from '../test/collabFakes.js';
import { Position, Uri, mockState, resetMock } from '../test/vscode-mock.js';
import { CollabManager, type CollabEditorBridge, type CollabManagerDeps, type LocalRelay } from './manager.js';
import { COLLAB_RTC_EDGE } from '../constants.js';
import type { RtcEdgeConfig } from './rtcEdge.js';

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

/** Chave pública P-256 comprimida válida (base64url), como a do `#h=` dos convites. */
function hostKeyParam(): string {
  const ecdh = createECDH('prime256v1');
  ecdh.generateKeys();
  return ecdh.getPublicKey(null, 'compressed').toString('base64url');
}

describe('P2P via rtc-edge (API interna, fase 6B.4)', () => {
  const HOST_KEY = hostKeyParam();
  const p2pLink = `http://192.168.0.10:3000/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}&h=${HOST_KEY}`;

  interface EdgeHarness extends Harness {
    edges: FakeRtcEdge[];
    configs: RtcEdgeConfig[];
    wsUrls: Array<{ url: string; edge: FakeRtcEdge | undefined }>;
  }

  function setupEdge(mode: 'ok' | 'fail', edgeMode: FakeRtcEdge['mode'], hostKey?: string): EdgeHarness {
    const edges: FakeRtcEdge[] = [];
    const configs: RtcEdgeConfig[] = [];
    const wsUrls: EdgeHarness['wsUrls'] = [];
    const transports: MemoryTransport[] = [];
    const h = setup({
      resolveCliPath: async () => 'dbml',
      launchEdge: async (_cli, config) => {
        configs.push(config);
        if (mode === 'fail') throw new Error('dbml: command not found');
        const edge = new FakeRtcEdge(edgeMode, hostKey);
        edges.push(edge);
        return edge;
      },
      createTransport: (url, _token, _name, edge) => {
        const t = new MemoryTransport();
        transports.push(t);
        wsUrls.push({ url, edge: edge as FakeRtcEdge | undefined });
        return t;
      },
    });
    return { ...h, transports, edges, configs, wsUrls };
  }

  it('entrar com #h=: sobe o edge (segredos só na config), aponta o transporte para o WS local e para o edge ao sair', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(h.configs).toHaveLength(1);
    expect(h.configs[0]).toMatchObject({ mode: COLLAB_RTC_EDGE.MODE.GUEST, invite: p2pLink, allow_p2p: true });
    expect(h.configs[0].edge_token).toMatch(/^[0-9a-f]{32}$/);
    expect(h.wsUrls[0].url).toBe(h.edges[0].wsUrl(TEST_ROOM_ID));
    expect(h.wsUrls[0].edge).toBe(h.edges[0]);
    expect(h.manager.transportStatus()).toBe('ws');
    h.edges[0].emit({ event: 'transport', via: 'rtc' });
    expect(h.manager.transportStatus()).toBe('rtc');
    await run(COLLAB_COMMAND.LEAVE);
    expect(h.edges[0].stopped).toBe(1);
  });

  it('sem CLI: cai no WebSocket direto e mostra a dica de instalação', async () => {
    const h = setupEdge('fail', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(h.manager.current).toBeDefined();
    expect(h.wsUrls[0].url).toContain('192.168.0.10:3000');
    expect(h.wsUrls[0].edge).toBeUndefined();
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.P2P_CLI_HINT);
    expect(h.manager.transportStatus()).toBe('ws');
  });

  it('link sem #h= não sobe edge; host web (sem launchEdge) fica no WS sem dica', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    expect(h.configs).toEqual([]);
    await run(COLLAB_COMMAND.LEAVE);

    const web = setup();
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(web.manager.current).toBeDefined();
    expect(mockState.messages.infos).not.toContain(COLLAB_TEXT.P2P_CLI_HINT);
    await expect(web.manager.hostDirect()).resolves.toBe(false);
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.P2P_UNAVAILABLE);
  });

  it('Host P2P via relay: edge no modo host, convites levam #h= e a sessão usa o WS local', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'https://relay.example.com' };
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.HOST, HOST_KEY);
    await h.manager.hostP2pViaRelay();
    expect(h.configs[0]).toMatchObject({ mode: COLLAB_RTC_EDGE.MODE.HOST, ws_url: expect.stringContaining('relay.example.com') });
    expect(h.configs[0].room_key).toBeTruthy();
    expect(h.wsUrls[0].url).toBe(h.edges[0].wsUrl(h.configs[0].room_id!));
    await run(COLLAB_COMMAND.COPY_EDITOR_LINK);
    expect(parseInviteLink(mockState.clipboardText)!.hostKey).toBe(HOST_KEY);
    await run(COLLAB_COMMAND.LEAVE);
    expect(h.edges[0].stopped).toBe(1);
  });

  it('relay recusou o registro: o edge é encerrado', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'https://relay.example.com' };
    const edges: FakeRtcEdge[] = [];
    const h = setup(
      { resolveCliPath: async () => 'dbml', launchEdge: async () => (edges[edges.length] = new FakeRtcEdge(COLLAB_RTC_EDGE.MODE.HOST, HOST_KEY)) },
      429
    );
    await h.manager.hostP2pViaRelay();
    expect(h.manager.current).toBeUndefined();
    expect(edges[0].stopped).toBe(1);
  });

  it('sala direta (Host): convite e resposta passam pelo canal de controle do edge', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await expect(h.manager.hostDirect()).resolves.toBe(true);
    expect(h.configs[0]).toMatchObject({ mode: COLLAB_RTC_EDGE.MODE.DIRECT_HOST });
    expect(h.configs[0].tokens).toBeDefined();
    const edge = h.edges[0];

    const invite = h.manager.createDirectInvite('viewer');
    await settle();
    expect(edge.sent).toEqual([{ cmd: COLLAB_RTC_EDGE.CMD.CREATE_DIRECT_INVITE, role: 'viewer' }]);
    edge.emit({ event: 'direct_invite', link: 'http://x/#o=1', upgrade_id: 'u1', role: 'viewer', expires_in_ms: 5000 });
    await expect(invite).resolves.toMatchObject({ link: 'http://x/#o=1', role: 'viewer', upgradeId: 'u1' });

    const accepted = h.manager.acceptDirectAnswer('  dbml-answer:abc  ');
    await settle();
    expect(edge.sent.at(-1)).toEqual({ cmd: COLLAB_RTC_EDGE.CMD.ACCEPT_ANSWER, code: 'dbml-answer:abc' });
    edge.emit({ event: 'direct_accepted', link_id: 'L1' });
    await expect(accepted).resolves.toBe('L1');
  });

  it('convite/resposta só valem em sala direta (Host)', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    await expect(h.manager.createDirectInvite()).rejects.toThrow(COLLAB_TEXT.EDGE_NOT_DIRECT_HOST);
  });

  it('entrar com convite direto: devolve o código de resposta e copia para a área de transferência', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_GUEST);
    const directLink = `${p2pLink}&o=OFFER&os=SIG`;
    const pending = h.manager.joinDirect(directLink);
    await settle();
    h.edges[0].emit({ event: 'direct_answer', code: 'dbml-answer:xyz', upgrade_id: 'u1' });
    await expect(pending).resolves.toBe('dbml-answer:xyz');
    expect(h.configs[0]).toMatchObject({ mode: COLLAB_RTC_EDGE.MODE.DIRECT_GUEST, invite: directLink });
    expect(h.manager.current).toBeDefined();

    // Pelo comando "Entrar com link", o código vai para a área de transferência.
    await run(COLLAB_COMMAND.LEAVE);
    const viaCommand = run(COLLAB_COMMAND.JOIN, directLink);
    await settle();
    h.edges[1].emit({ event: 'direct_answer', code: 'dbml-answer:two', upgrade_id: 'u2' });
    await viaCommand;
    expect(mockState.clipboardText).toBe('dbml-answer:two');
  });

  it('convite direto incompleto é recusado sem subir o edge', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_GUEST);
    await expect(h.manager.joinDirect(`${p2pLink}&o=OFFER`)).resolves.toBeUndefined();
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.INVALID_DIRECT_LINK);
    expect(h.configs).toEqual([]);
  });

  it('edge que morre com a sala em uso encerra a sessão com aviso', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    h.edges[0].exit();
    expect(h.manager.current).toBeUndefined();
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.EDGE_EXITED);
  });

  it('setP2pEnabled(false) manda force_relay ao edge', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    h.manager.setP2pEnabled(false);
    h.manager.setP2pEnabled(true);
    expect(h.edges[0].sent).toEqual([
      { cmd: COLLAB_RTC_EDGE.CMD.FORCE_RELAY },
      { cmd: COLLAB_RTC_EDGE.CMD.SET_P2P_ENABLED, enabled: true },
    ]);
  });

  // --- UI nativa (fase 7.3) ---------------------------------------------------------------------

  const pick = (label: string) => (items: Array<{ label: string }>) => items.find((i) => i.label === label);
  const firstEdge = (h: EdgeHarness): FakeRtcEdge => h.edges[0];
  const contextCalls = (key: string) => mockState.executed.filter((e) => e.command === 'setContext' && e.args[0] === key).map((e) => e.args[1]);

  it('seletor de hospedagem: modos existentes intactos + duas Salas P2P com aviso de IP no detail', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    mockState.quickPickChoose = null;
    await run(COLLAB_COMMAND.SHOW_ACTIONS);
    const items = mockState.quickPickCalls[0].items as Array<{ label: string; detail?: string; command: string; args?: unknown[] }>;
    expect(items.map((i) => i.command)).toEqual([
      COLLAB_COMMAND.HOST_RELAY,
      COLLAB_COMMAND.HOST_P2P,
      COLLAB_COMMAND.HOST_P2P,
      COLLAB_COMMAND.JOIN,
    ]);
    const p2p = items.filter((i) => i.command === COLLAB_COMMAND.HOST_P2P);
    expect(p2p.map((i) => [i.label, i.args])).toEqual([
      [COLLAB_TEXT.ACTION_HOST_P2P_RELAY, ['relay']],
      [COLLAB_TEXT.ACTION_HOST_P2P_DIRECT, ['direct']],
    ]);
    for (const item of p2p) expect(item.detail).toContain(COLLAB_TEXT.P2P_IP_WARNING);
    expect(items.filter((i) => i.command !== COLLAB_COMMAND.HOST_P2P).every((i) => !i.detail)).toBe(true);
    void h;
  });

  it('seletor: no host web (sem CLI) as Salas P2P ficam ocultas', async () => {
    setup();
    await run(COLLAB_COMMAND.SHOW_ACTIONS);
    const items = mockState.quickPickCalls[0].items as Array<{ command: string }>;
    expect(items.map((i) => i.command)).toEqual([COLLAB_COMMAND.HOST_RELAY, COLLAB_COMMAND.JOIN]);
  });

  it('escolher uma Sala P2P executa o comando com a variante', async () => {
    setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    mockState.quickPickChoose = pick(COLLAB_TEXT.ACTION_HOST_P2P_DIRECT);
    await run(COLLAB_COMMAND.SHOW_ACTIONS);
    expect(mockState.executed).toContainEqual({ command: COLLAB_COMMAND.HOST_P2P, args: ['direct'] });
  });

  it('comando hospedar sala P2P sem variante pergunta; relay hospeda com aviso não-modal de IP', async () => {
    mockState.config['dbmodeling.collabRelayUrl'] = { globalValue: 'https://relay.example.com' };
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.HOST, HOST_KEY);
    mockState.quickPickChoose = pick(COLLAB_TEXT.ACTION_HOST_P2P_RELAY);
    await run(COLLAB_COMMAND.HOST_P2P);
    expect(mockState.quickPickCalls.at(-1)!.items.map((i: { label: string }) => i.label)).toEqual([
      COLLAB_TEXT.ACTION_HOST_P2P_RELAY,
      COLLAB_TEXT.ACTION_HOST_P2P_DIRECT,
    ]);
    expect(h.configs[0].mode).toBe(COLLAB_RTC_EDGE.MODE.HOST);
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.P2P_IP_WARNING);
    expect(mockState.messages.warnings).toEqual([]);
  });

  it('comando hospedar sala P2P cancelado não faz nada; variante direta hospeda sem servidor', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    mockState.quickPickChoose = null;
    await run(COLLAB_COMMAND.HOST_P2P);
    expect(h.configs).toEqual([]);
    await run(COLLAB_COMMAND.HOST_P2P, 'direct');
    expect(h.configs[0].mode).toBe(COLLAB_RTC_EDGE.MODE.DIRECT_HOST);
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.P2P_IP_WARNING);
  });

  it('convidado de Sala P2P: aviso de IP com "Forçar via relay" que manda force_relay ao edge', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    mockState.infoAnswers.push(COLLAB_TEXT.BUTTON_FORCE_RELAY);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    await settle();
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.P2P_IP_WARNING);
    expect(mockState.infoItems[mockState.messages.infos.indexOf(COLLAB_TEXT.P2P_IP_WARNING)]).toEqual([COLLAB_TEXT.BUTTON_FORCE_RELAY]);
    expect(firstEdge(h).sent).toEqual([{ cmd: COLLAB_RTC_EDGE.CMD.FORCE_RELAY }]);
  });

  it('link sem #h= (modos existentes) não mostra nenhum aviso novo', async () => {
    setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    expect(mockState.messages.infos).toEqual([]);
  });

  it('settings: allowAsGuest=false mantém o convidado no relay (sem aviso); STUN configurado vai ao edge', async () => {
    mockState.config['dbmodeling.collab.p2p.allowAsGuest'] = { globalValue: false };
    mockState.config['dbmodeling.collab.p2p.stunServers'] = { globalValue: [] };
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(h.configs[0]).toMatchObject({ allow_p2p: false, stun_servers: [] });
    expect(mockState.messages.infos).toEqual([]);
  });

  it('settings: padrões (allowAsGuest=true, dois STUN públicos) e lista inválida volta ao padrão', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(h.configs[0]).toMatchObject({ allow_p2p: true, stun_servers: COLLAB_RTC.DEFAULT_STUN_SERVERS });
    await run(COLLAB_COMMAND.LEAVE);
    mockState.config['dbmodeling.collab.p2p.stunServers'] = { globalValue: 'stun:x' };
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(h.configs[1].stun_servers).toEqual(COLLAB_RTC.DEFAULT_STUN_SERVERS);
  });

  it('status: statusbar e view mostram Via relay / Conectando direto… / Direto (P2P) só em sala P2P', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    welcome(h.transports[0], 'me', 'editor', [{ peer_id: 'desk', display_name: 'Bia', color: '#00b1ba', role: 'host' }]);
    const view = mockState.treeViews.at(-1)!;
    expect(statusItem().text).toBe(COLLAB_TEXT.statusWithTransport(COLLAB_TEXT.status('Editor', 2), COLLAB_TEXT.TRANSPORT_RELAY));
    expect(view.description).toBe(COLLAB_TEXT.TRANSPORT_RELAY);
    firstEdge(h).emit({ event: 'transport', via: 'connecting' });
    expect(statusItem().text).toContain(COLLAB_TEXT.TRANSPORT_CONNECTING);
    expect(view.description).toBe(COLLAB_TEXT.TRANSPORT_CONNECTING);
    firstEdge(h).emit({ event: 'transport', via: 'rtc' });
    expect(statusItem().text).toContain(COLLAB_TEXT.TRANSPORT_DIRECT);
    expect(statusItem().tooltip).toContain(COLLAB_TEXT.TRANSPORT_DIRECT);

    // O Host (único link possível do convidado) ganha o ícone de link direto; o próprio usuário não.
    const [self, host] = h.manager.getChildren();
    const hostItem = h.manager.getTreeItem(host);
    expect(decodeURIComponent(String((hostItem.iconPath as { toString(): string }).toString()))).toContain('<rect');
    expect(hostItem.description).toContain(COLLAB_TEXT.PEER_DIRECT);
    expect(h.manager.getTreeItem(self).description).not.toContain(COLLAB_TEXT.PEER_DIRECT);
    await run(COLLAB_COMMAND.LEAVE);
    expect(view.description).toBeUndefined();
  });

  it('sala sem P2P não mostra transporte na statusbar nem na view', async () => {
    const h = setup();
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    welcome(h.transports[0], 'me', 'editor');
    expect(statusItem().text).toBe(COLLAB_TEXT.status('Editor', 1));
    expect(mockState.treeViews.at(-1)!.description).toBeUndefined();
  });

  it('forçar via relay e alternar conexão direta: edge recebe os comandos e o status avisa', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    expect(contextCalls('dbmodeling.collabP2p').at(-1)).toBe(true);
    await run(COLLAB_COMMAND.FORCE_RELAY);
    expect(firstEdge(h).sent).toEqual([{ cmd: COLLAB_RTC_EDGE.CMD.FORCE_RELAY }]);
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.P2P_DISABLED);
    // Já desligado: alternar liga de novo.
    await run(COLLAB_COMMAND.TOGGLE_P2P);
    expect(firstEdge(h).sent.at(-1)).toEqual({ cmd: COLLAB_RTC_EDGE.CMD.SET_P2P_ENABLED, enabled: true });
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.P2P_ENABLED);
    await run(COLLAB_COMMAND.TOGGLE_P2P);
    expect(firstEdge(h).sent.at(-1)).toEqual({ cmd: COLLAB_RTC_EDGE.CMD.FORCE_RELAY });
  });

  it('forçar via relay/alternar fora de sala P2P: erro curto, sem modal', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.FORCE_RELAY);
    expect(mockState.messages.errors).toEqual([COLLAB_TEXT.NOT_IN_ROOM]);
    await run(COLLAB_COMMAND.JOIN, `http://h:1/#room=${TEST_ROOM_ID}&t=tok&k=${ROOM_KEY}`);
    await run(COLLAB_COMMAND.TOGGLE_P2P);
    expect(mockState.messages.errors.at(-1)).toBe(COLLAB_TEXT.P2P_NOT_IN_ROOM);
    expect(h.edges).toEqual([]);
  });

  it('sala direta não tem relay: forçar via relay recusa', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await h.manager.hostDirect();
    await run(COLLAB_COMMAND.FORCE_RELAY);
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.P2P_DIRECT_NO_RELAY);
    expect(firstEdge(h).sent).toEqual([]);
  });

  it('convidar sem servidor: pergunta o papel, copia o convite e avisa (sem modal)', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await h.manager.hostDirect();
    expect(contextCalls('dbmodeling.collabDirectHost').at(-1)).toBe(true);
    mockState.quickPickChoose = pick(COLLAB_TEXT.INVITE_ROLE_VIEWER);
    const pending = run(COLLAB_COMMAND.INVITE_DIRECT);
    await settle();
    expect(firstEdge(h).sent).toEqual([{ cmd: COLLAB_RTC_EDGE.CMD.CREATE_DIRECT_INVITE, role: 'viewer' }]);
    firstEdge(h).emit({ event: 'direct_invite', link: 'http://x/#o=1', upgrade_id: 'u1', role: 'viewer', expires_in_ms: 300_000 });
    await pending;
    expect(mockState.clipboardText).toBe('http://x/#o=1');
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.directInviteCopied('Viewer', 5));
  });

  it('convidar sem servidor sem sala: hospeda a sala direta antes de convidar; papel cancelado não gera convite', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    mockState.quickPickChoose = null;
    await run(COLLAB_COMMAND.INVITE_DIRECT);
    expect(h.manager.current).toBeDefined();
    expect(firstEdge(h).sent).toEqual([]);
  });

  it('convidar sem servidor numa sala que não é direta: erro', async () => {
    setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    mockState.quickPickChoose = pick(COLLAB_TEXT.INVITE_ROLE_EDITOR);
    await run(COLLAB_COMMAND.INVITE_DIRECT);
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.EDGE_NOT_DIRECT_HOST);
  });

  it('aceitar resposta de convidado: InputBox, edge recebe o código e o usuário é avisado; erros viram texto claro', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await h.manager.hostDirect();
    mockState.inputBoxAnswers.push('  dbml-answer:abc ');
    const pending = run(COLLAB_COMMAND.ACCEPT_ANSWER);
    await settle();
    expect(firstEdge(h).sent.at(-1)).toEqual({ cmd: COLLAB_RTC_EDGE.CMD.ACCEPT_ANSWER, code: 'dbml-answer:abc' });
    firstEdge(h).emit({ event: 'direct_accepted', link_id: 'L1' });
    await pending;
    expect(mockState.messages.infos).toContain(COLLAB_TEXT.DIRECT_ANSWER_ACCEPTED);

    mockState.inputBoxAnswers.push('dbml-answer:dup');
    const failing = run(COLLAB_COMMAND.ACCEPT_ANSWER);
    await settle();
    firstEdge(h).emit({ event: 'error', code: 'direct_failed', message: 'convite já usado' });
    await failing;
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.INVITE_USED);
  });

  it('aceitar resposta: cancelar o InputBox não manda nada; fora de sala direta erra', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await run(COLLAB_COMMAND.ACCEPT_ANSWER);
    expect(mockState.messages.errors).toEqual([COLLAB_TEXT.NOT_IN_ROOM]);
    await h.manager.hostDirect();
    await run(COLLAB_COMMAND.ACCEPT_ANSWER);
    expect(firstEdge(h).sent).toEqual([]);
  });

  it('entrar com convite direto: código de resposta copiado e aviso de IP sem "Forçar via relay"', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_GUEST);
    const run1 = run(COLLAB_COMMAND.JOIN, `${p2pLink}&o=OFFER&os=SIG`);
    await settle();
    firstEdge(h).emit({ event: 'direct_answer', code: 'dbml-answer:xyz', upgrade_id: 'u1' });
    await run1;
    expect(mockState.clipboardText).toBe('dbml-answer:xyz');
    expect(mockState.messages.infos).toEqual(expect.arrayContaining([COLLAB_TEXT.DIRECT_ANSWER_COPIED, COLLAB_TEXT.P2P_IP_WARNING]));
    expect(mockState.infoItems[mockState.messages.infos.indexOf(COLLAB_TEXT.P2P_IP_WARNING)]).toEqual([]);
  });

  it('convite direto expirado/adulterado: mensagem clara e edge encerrado', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_GUEST);
    const pending = run(COLLAB_COMMAND.JOIN, `${p2pLink}&o=OFFER&os=SIG`);
    await settle();
    firstEdge(h).emit({ event: 'error', code: 'invalid_invite', message: 'assinatura inválida' });
    await pending;
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.INVITE_INVALID);
    expect(firstEdge(h).stopped).toBe(1);
    expect(h.manager.current).toBeUndefined();
  });

  it('link direto fechou (convidado) ou convite expirou (Host): avisos não-modais', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_GUEST);
    const pending = run(COLLAB_COMMAND.JOIN, `${p2pLink}&o=OFFER&os=SIG`);
    await settle();
    firstEdge(h).emit({ event: 'direct_answer', code: 'dbml-answer:xyz', upgrade_id: 'u1' });
    await pending;
    firstEdge(h).emit({ event: 'direct_closed', reason: 'ice_failed' });
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.DIRECT_LOST);

    await run(COLLAB_COMMAND.LEAVE);
    const host = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await host.manager.hostDirect();
    host.edges[0].emit({ event: 'error', code: 'invite_expired', message: 'u1' });
    expect(mockState.messages.warnings.map((w) => w.message)).toContain(COLLAB_TEXT.INVITE_EXPIRED);
  });

  it('sala direta (convidado): "Tentando de novo (2/3)…" durante a retentativa e falha final distinta', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_GUEST);
    const pending = run(COLLAB_COMMAND.JOIN, `${p2pLink}&o=OFFER&os=SIG`);
    await settle();
    firstEdge(h).emit({ event: 'direct_answer', code: 'dbml-answer:xyz', upgrade_id: 'u1' });
    await pending;
    welcome(h.transports[0], 'me', 'editor', [{ peer_id: 'desk', display_name: 'Bia', color: '#00b1ba', role: 'host' }]);
    const view = mockState.treeViews.at(-1)!;

    firstEdge(h).emit({ event: 'direct_reconnecting', attempt: 2, max: 3 });
    expect(statusItem().text).toContain(COLLAB_TEXT.directRetrying(2, 3));
    expect(view.description).toBe(COLLAB_TEXT.directRetrying(2, 3));

    firstEdge(h).emit({ event: 'transport', via: 'rtc' });
    expect(view.description).toBe(COLLAB_TEXT.TRANSPORT_DIRECT);
    // a próxima queda começa do zero: sem retentativa anunciada, volta a "Conectando direto…"
    firstEdge(h).emit({ event: 'transport', via: 'connecting' });
    expect(view.description).toBe(COLLAB_TEXT.TRANSPORT_CONNECTING);

    firstEdge(h).emit({ event: 'direct_closed', reason: COLLAB_RTC_EDGE.REASON_DIRECT_RECONNECT_EXHAUSTED });
    expect(mockState.messages.errors).toContain(COLLAB_TEXT.DIRECT_RECONNECT_EXHAUSTED);
    expect(mockState.messages.errors).not.toContain(COLLAB_TEXT.DIRECT_LOST);
  });

  it('Host de sala direta: todo participante aparece com o ícone de link direto', async () => {
    const h = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await h.manager.hostDirect();
    welcome(h.transports[0], 'me', 'host', [{ peer_id: 'g1', display_name: 'Caio', color: '#4eb068', role: 'editor' }]);
    expect(statusItem().text).toContain(COLLAB_TEXT.TRANSPORT_DIRECT);
    const guest = h.manager.getChildren()[1];
    expect(h.manager.getTreeItem(guest).description).toContain(COLLAB_TEXT.PEER_DIRECT);
  });

  it('com sessão aberta, o seletor oferece só as ações P2P pertinentes ao tipo de sala', async () => {
    const direct = setupEdge('ok', COLLAB_RTC_EDGE.MODE.DIRECT_HOST, HOST_KEY);
    await direct.manager.hostDirect();
    await run(COLLAB_COMMAND.SHOW_ACTIONS);
    const commandsOf = () => (mockState.quickPickCalls.at(-1)!.items as Array<{ command: string }>).map((i) => i.command);
    expect(commandsOf()).toEqual(expect.arrayContaining([COLLAB_COMMAND.INVITE_DIRECT, COLLAB_COMMAND.ACCEPT_ANSWER]));
    expect(commandsOf()).not.toContain(COLLAB_COMMAND.FORCE_RELAY);
    await run(COLLAB_COMMAND.LEAVE);

    const guest = setupEdge('ok', COLLAB_RTC_EDGE.MODE.GUEST);
    await run(COLLAB_COMMAND.JOIN, p2pLink);
    await run(COLLAB_COMMAND.SHOW_ACTIONS);
    expect(commandsOf()).toEqual(expect.arrayContaining([COLLAB_COMMAND.TOGGLE_P2P, COLLAB_COMMAND.FORCE_RELAY]));
    expect(commandsOf()).not.toContain(COLLAB_COMMAND.ACCEPT_ANSWER);
    void guest;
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

  it('settings P2P no manifesto: allowAsGuest (true) e STUN (dois públicos), com descrição traduzida', () => {
    const props = manifest.contributes.configuration.properties;
    const guest = props[`${COLLAB_SETTING.SECTION}.${COLLAB_SETTING.P2P_ALLOW_AS_GUEST}`];
    const stun = props[`${COLLAB_SETTING.SECTION}.${COLLAB_SETTING.P2P_STUN_SERVERS}`];
    expect(guest).toMatchObject({ type: 'boolean', default: true });
    expect(stun).toMatchObject({ type: 'array', items: { type: 'string' } });
    expect(stun.default).toEqual([...COLLAB_RTC.DEFAULT_STUN_SERVERS]);
    for (const nls of ['package.nls.json', 'package.nls.pt-br.json']) {
      const messages = read(nls);
      for (const setting of [guest, stun]) expect(messages[String(setting.description).replace(/%/g, '')]).toBeTruthy();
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
