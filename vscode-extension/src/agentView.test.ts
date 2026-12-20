import { beforeEach, describe, expect, it } from 'vitest';
import type * as vscode from 'vscode';
import {
  AGENT_COMMAND,
  AGENT_EVENT,
  AGENT_HOST_MESSAGE,
  AGENT_HOST_STATUS,
  AGENT_VIEW_COMMAND,
  BRIDGE_FS,
  CONNECTION_STATE,
  type AgentViewState,
  type DiscoveredAgent,
} from '../shared/agent.js';
import { ELEMENT_KIND } from '../shared/protocol.js';
import { AGENT_BRIDGE, AGENT_COMMAND_ID, AGENT_CONTEXT_KEY, AGENT_TEXT, AGENT_VIEW_ID, BUILTIN_COMMAND, WEBVIEW_AGENT_BUNDLE } from './constants.js';
import { DiagramEditorStore } from './diagramStore.js';
import { registerAgent, type AgentLauncher } from './agentView.js';
import { fakeContext } from './test/harness.js';
import { FakeBridgeProcess } from './test/fakeBridgeProcess.js';
import { mockState, Position, resetMock, Uri, type WorkspaceEdit } from './test/vscode-mock.js';

const DOC_URI = 'file:///ws/schema.dbml';
const BINARY = { command: '/ext/bin/linux-x64/dbml', source: 'bundled' } as const;
const agent = (id: string, installed = true): DiscoveredAgent => ({
  id,
  label: id.toUpperCase(),
  command: `${id}-acp`,
  args: ['--acp'],
  installed,
  source: 'registry',
  env: { K: 'v' },
});

const flush = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setImmediate(r));
};

function fakeView() {
  const posted: Array<{ type: string; state?: AgentViewState; action?: { type: string } }> = [];
  let receive: (m: unknown) => void = () => {};
  let disposeCb: () => void = () => {};
  const view = {
    webview: {
      options: {} as { enableScripts?: boolean },
      html: '',
      cspSource: 'vscode-webview://agent',
      postMessage: async (msg: never) => void posted.push(msg),
      asWebviewUri: (u: Uri) => u,
      onDidReceiveMessage: (cb: (m: unknown) => void) => {
        receive = cb;
        return { dispose() {} };
      },
    },
    onDidDispose: (cb: () => void) => {
      disposeCb = cb;
      return { dispose() {} };
    },
  };
  return {
    view: view as unknown as vscode.WebviewView,
    posted,
    send: async (message: unknown) => {
      receive(message);
      await flush();
    },
    dispose: () => disposeCb(),
  };
}

interface Setup {
  store: DiagramEditorStore;
  procs: FakeBridgeProcess[];
  editorId: string;
  openView(): Promise<ReturnType<typeof fakeView>>;
  launcher: { binary: typeof BINARY | undefined };
}

function setup(options: { open?: boolean } = {}): Setup {
  resetMock();
  mockState.workspaceFolders = [{ uri: Uri.file('/ws'), name: 'ws', index: 0 }];
  const { context } = fakeContext();
  (context as { extensionPath: string }).extensionPath = '/ext';
  const store = new DiagramEditorStore();
  const procs: FakeBridgeProcess[] = [];
  const state = { binary: BINARY as typeof BINARY | undefined };
  const launcher: AgentLauncher = {
    spawn: (command, args) => {
      const proc = new FakeBridgeProcess();
      proc.command = command;
      proc.args = args;
      procs.push(proc);
      return proc;
    },
    resolveBinary: () => state.binary,
  };
  registerAgent(context, store, () => undefined, launcher);
  let editorId = '';
  if (options.open !== false) {
    editorId = store.register(DOC_URI);
    store.setActive(editorId);
  }
  const provider = mockState.registeredWebviewViews[0].provider as vscode.WebviewViewProvider;
  return {
    store,
    procs,
    editorId,
    launcher: state,
    openView: async () => {
      const wv = fakeView();
      provider.resolveWebviewView(wv.view, {} as never, {} as never);
      await wv.send({ command: AGENT_VIEW_COMMAND.READY });
      return wv;
    },
  };
}

const lastState = (wv: ReturnType<typeof fakeView>): AgentViewState => {
  const snapshot = wv.posted.find((m) => m.type === AGENT_HOST_MESSAGE.SNAPSHOT);
  return snapshot!.state!;
};

describe('registro (20.5)', () => {
  it('registra a view do agente e as ações na command palette', () => {
    setup();
    expect(mockState.registeredWebviewViews.map((v) => v.viewId)).toEqual([AGENT_VIEW_ID]);
    for (const id of Object.values(AGENT_COMMAND_ID)) expect(mockState.commandHandlers.has(id), id).toBe(true);
    expect(mockState.executed).toContainEqual({ command: BUILTIN_COMMAND.SET_CONTEXT, args: [AGENT_CONTEXT_KEY, true] });
  });

  it('o webview carrega só o agent.js, com scripts habilitados e CSP sem wasm', () => {
    const { openView } = setup();
    return openView().then((wv) => {
      expect(wv.view.webview.options.enableScripts).toBe(true);
      expect(wv.view.webview.html).toContain(WEBVIEW_AGENT_BUNDLE);
      expect(wv.view.webview.html).not.toMatch(/wasm|canvas-web/);
    });
  });
});

describe('processo do agente (20.3)', () => {
  beforeEach(() => resetMock());

  it('ao abrir a view com um diagrama aberto, inicia o dbml embutido e pede a lista de agentes', async () => {
    const { openView, procs } = setup();
    const wv = await openView();
    expect(procs).toHaveLength(1);
    expect(procs[0].command).toBe(BINARY.command);
    expect(procs[0].args).toEqual([AGENT_BRIDGE.SUBCOMMAND, AGENT_BRIDGE.ROOT_FLAG, '/ws']);
    expect(procs[0].lines).toEqual([{ type: AGENT_COMMAND.LIST_AGENTS }]);
    expect(lastState(wv).host).toBe(AGENT_HOST_STATUS.OK);
  });

  it('eventos do bridge chegam à view; o fim inesperado do processo mostra Disconnected', async () => {
    const { openView, procs } = setup();
    const wv = await openView();
    procs[0].emit({ type: AGENT_EVENT.AGENTS_UPDATED, agents: [agent('claude')] });
    procs[0].emit({ type: AGENT_EVENT.STATE_CHANGED, state: CONNECTION_STATE.READY, agentName: 'Claude' });
    procs[0].end(1);
    await flush();
    const actions = wv.posted.filter((m) => m.type === AGENT_HOST_MESSAGE.ACTION).map((m) => m.action!.type);
    expect(actions).toEqual([AGENT_EVENT.AGENTS_UPDATED, AGENT_EVENT.STATE_CHANGED, AGENT_EVENT.STATE_CHANGED, AGENT_EVENT.ERROR]);
  });

  it('Tentar de novo depois da queda inicia um processo novo', async () => {
    const { openView, procs } = setup();
    const wv = await openView();
    procs[0].emit({ type: AGENT_EVENT.AGENTS_UPDATED, agents: [agent('claude')] });
    procs[0].end(1);
    await wv.send({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'claude' });
    expect(procs).toHaveLength(2);
    expect(procs[1].lines.map((l) => l.type)).toEqual([AGENT_COMMAND.CONNECT]);
  });

  it('fechar o último diagrama encerra o processo; fechar só um de dois não', async () => {
    const { openView, procs, store, editorId } = setup();
    const second = store.register('file:///ws/other.dbml');
    await openView();
    store.unregister(second);
    expect(procs[0].inputEnded).toBe(false);
    store.unregister(editorId);
    expect(procs[0].inputEnded).toBe(true);
    expect(procs[0].lines.at(-1)).toEqual({ type: AGENT_COMMAND.DISCONNECT });
  });

  it('o stderr do bridge vai para o canal de log do agente', async () => {
    const { openView, procs } = setup();
    await openView();
    procs[0].stderr('aviso do agente\n');
    expect(mockState.outputChannels.map((c) => c.lines)).toContainEqual(['aviso do agente']);
  });
});

describe('conectar e conversar (20.5)', () => {
  it('connect usa o perfil da lista do núcleo (e instalação quando não instalado)', async () => {
    const { openView, procs } = setup();
    const wv = await openView();
    procs[0].emit({ type: AGENT_EVENT.AGENTS_UPDATED, agents: [agent('claude'), agent('novo', false)] });
    await wv.send({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'claude' });
    await wv.send({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'novo' });
    expect(procs[0].lines.slice(1)).toEqual([
      { type: AGENT_COMMAND.CONNECT, profile: { id: 'claude', label: 'CLAUDE', command: 'claude-acp', args: ['--acp'], env: { K: 'v' } } },
      { type: AGENT_COMMAND.INSTALL_AND_CONNECT, agent: agent('novo', false) },
    ]);
  });

  it('o prompt leva o contexto do diagrama (arquivo, tabela selecionada) e entra no transcript', async () => {
    const { openView, procs, store, editorId } = setup();
    store.setSelection(editorId, { kind: ELEMENT_KIND.TABLE, name: 'users' });
    const wv = await openView();
    await wv.send({ command: AGENT_VIEW_COMMAND.SEND_PROMPT, text: 'crie orders' });
    expect(procs[0].lines.at(-1)).toMatchObject({
      type: AGENT_COMMAND.SEND_PROMPT,
      text: 'crie orders',
      context: { dbmlPath: '/ws/schema.dbml', selectedTable: 'users' },
    });
    expect(wv.posted.at(-1)?.action).toEqual({ type: 'userPrompt', text: 'crie orders' });
  });

  it('permissão respondida vai ao bridge e sai da lista de pendentes', async () => {
    const { openView, procs } = setup();
    const wv = await openView();
    await wv.send({
      command: AGENT_VIEW_COMMAND.RESOLVE_PERMISSION,
      requestId: 'perm-1',
      decision: { outcome: 'selected', optionId: 'allow' },
    });
    expect(procs[0].lines.at(-1)).toEqual({
      type: AGENT_COMMAND.RESOLVE_PERMISSION,
      requestId: 'perm-1',
      decision: { outcome: 'selected', optionId: 'allow' },
    });
    expect(wv.posted.at(-1)?.action).toEqual({ type: 'permissionResolved', requestId: 'perm-1' });
  });

  it('o agente grava o .dbml aberto: WorkspaceEdit no buffer e o bridge recebe handled=true', async () => {
    const { openView, procs } = setup();
    const uri = Uri.parse(DOC_URI);
    mockState.textDocuments.set(uri.toString(), {
      uri,
      getText: () => 'Table a {}',
      lineCount: 1,
      lineAt: () => ({ range: { end: new Position(0, 10) } }),
    });
    let applied: WorkspaceEdit | undefined;
    mockState.afterApplyEdit = (edit) => void (applied = edit);
    await openView();
    procs[0].emit({ type: BRIDGE_FS.WRITE, id: 5, path: '/ws/schema.dbml', content: 'Table b {}' });
    await flush();
    expect(applied?.replacements[0]?.text).toBe('Table b {}');
    expect(procs[0].lines.at(-1)).toEqual({ type: BRIDGE_FS.WRITE_RESULT, id: 5, handled: true });
  });
});

describe('segurança (20.6)', () => {
  it('workspace não confiável: a view explica e nenhum processo é iniciado', async () => {
    const { openView, procs } = setup();
    mockState.isTrusted = false;
    const wv = await openView();
    expect(lastState(wv).host).toBe(AGENT_HOST_STATUS.UNTRUSTED);
    await wv.send({ command: AGENT_VIEW_COMMAND.REFRESH_AGENTS });
    await wv.send({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'qualquer' });
    expect(procs).toHaveLength(0);
  });

  it('ao confiar no workspace a view passa a funcionar', async () => {
    const { openView, procs } = setup();
    mockState.isTrusted = false;
    await openView();
    mockState.isTrusted = true;
    mockState.trustListeners.forEach((l) => l());
    await flush();
    expect(procs).toHaveLength(1);
  });

  it('sem o executável da plataforma e sem dbml no PATH: explica e não inicia processo', async () => {
    const { openView, procs, launcher } = setup();
    launcher.binary = undefined;
    const wv = await openView();
    expect(lastState(wv).host).toBe(AGENT_HOST_STATUS.NO_BINARY);
    expect(procs).toHaveLength(0);
  });

  it('sem diagrama aberto: nenhum processo (o painel pede um .dbml)', async () => {
    const { openView, procs } = setup({ open: false });
    const wv = await openView();
    expect(lastState(wv).host).toBe(AGENT_HOST_STATUS.NO_DOCUMENT);
    expect(procs).toHaveLength(0);
  });

  it('comando arbitrário vindo da view é recusado: só o id de um agente da lista inicia algo', async () => {
    const { openView, procs } = setup();
    const wv = await openView();
    procs[0].emit({ type: AGENT_EVENT.AGENTS_UPDATED, agents: [agent('claude')] });
    const before = procs[0].written.length;
    await wv.send({ command: 'connect', profile: { label: 'x', command: 'calc.exe', args: [] } });
    await wv.send({ command: 'spawn', file: 'calc.exe' });
    await wv.send({ command: AGENT_VIEW_COMMAND.CONNECT, agentId: 'calc.exe' });
    expect(procs[0].written).toHaveLength(before);
    expect(procs).toHaveLength(1);
    expect(wv.posted.at(-1)?.action).toEqual({ type: AGENT_EVENT.ERROR, message: AGENT_TEXT.UNKNOWN_AGENT });
  });
});

describe('command palette (20.5)', () => {
  it('conectar abre a lista e conecta o agente escolhido', async () => {
    const { openView, procs } = setup();
    await openView();
    procs[0].emit({ type: AGENT_EVENT.AGENTS_UPDATED, agents: [agent('claude'), agent('codex')] });
    mockState.quickPickChoose = (items) => items.find((i) => i.id === 'codex');
    await (mockState.commandHandlers.get(AGENT_COMMAND_ID.CONNECT) as () => Promise<void>)();
    expect(procs[0].lines.at(-1)).toMatchObject({ type: AGENT_COMMAND.CONNECT, profile: { id: 'codex' } });
  });

  it('cancelar e desconectar escrevem o comando no bridge', async () => {
    const { openView, procs } = setup();
    await openView();
    mockState.commandHandlers.get(AGENT_COMMAND_ID.CANCEL)?.();
    mockState.commandHandlers.get(AGENT_COMMAND_ID.DISCONNECT)?.();
    expect(procs[0].lines.slice(-2)).toEqual([{ type: AGENT_COMMAND.CANCEL_TURN }, { type: AGENT_COMMAND.DISCONNECT }]);
  });

  it('autenticar usa o único método pedido pelo agente, ou avisa que não há', async () => {
    const { openView, procs } = setup();
    await openView();
    const run = mockState.commandHandlers.get(AGENT_COMMAND_ID.AUTHENTICATE) as () => Promise<void>;
    await run();
    expect(mockState.messages.infos).toContain(AGENT_TEXT.NO_AUTH);
    procs[0].emit({ type: AGENT_EVENT.AUTH_REQUIRED, methods: [{ id: 'oauth', name: 'Entrar' }] });
    await run();
    expect(procs[0].lines.at(-1)).toEqual({ type: AGENT_COMMAND.AUTHENTICATE, methodId: 'oauth' });
  });
});
