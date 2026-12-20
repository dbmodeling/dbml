import { beforeEach, describe, expect, it } from 'vitest';
import type * as vscode from 'vscode';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND, type ElementKind, type HostToProperties } from '../shared/protocol.js';
import { BUILTIN_COMMAND, NATIVE_FLOW_COMMAND, TREE_COMMAND, VIEW_ID, WEBVIEW_PROPERTIES_BUNDLE } from './constants.js';
import { DiagramEditorStore } from './diagramStore.js';
import { registerPropertiesView } from './propertiesView.js';
import { fakeContext } from './test/harness.js';
import { mockState, Position, resetMock, Uri, WorkspaceEdit } from './test/vscode-mock.js';

function registerDoc(uriStr: string, text: string, version = 1) {
  const uri = Uri.parse(uriStr);
  const doc = {
    uri,
    text,
    version,
    getText() {
      return this.text;
    },
    lineCount: text.split('\n').length,
    lineAt: () => ({ range: { end: new Position(0, 0) } }),
  };
  mockState.textDocuments.set(uriStr, doc as never);
  return doc;
}

function createFakeWebviewView() {
  const posted: HostToProperties[] = [];
  let receive: (m: unknown) => void = () => {};
  let disposeCb: () => void = () => {};
  const shown: boolean[] = [];
  const view = {
    show: (preserveFocus?: boolean) => void shown.push(Boolean(preserveFocus)),
    webview: {
      options: {},
      html: '',
      cspSource: 'vscode-webview://props-csp',
      postMessage: async (msg: HostToProperties) => {
        posted.push(msg);
        return true;
      },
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
    shown,
    posted,
    send: async (msg: unknown) => {
      receive(msg);
      for (let i = 0; i < 10; i++) await new Promise((r) => setImmediate(r));
    },
    dispose: () => disposeCb(),
  };
}

describe('PropertiesViewProvider (ticket 13)', () => {
  beforeEach(() => resetMock());

  it('registra o WebviewViewProvider no VIEW_ID.PROPERTIES e gera HTML com properties.js', () => {
    const { context } = fakeContext();
    const store = new DiagramEditorStore();
    const provider = registerPropertiesView(context, store);

    expect(mockState.registeredWebviewViews).toHaveLength(1);
    expect(mockState.registeredWebviewViews[0].viewId).toBe(VIEW_ID.PROPERTIES);

    const wv = createFakeWebviewView();
    provider.resolveWebviewView(wv.view);
    expect(wv.view.webview.html).toContain(WEBVIEW_PROPERTIES_BUNDLE);
    expect(wv.view.webview.html).not.toContain('canvas-web');
  });

  it('o idioma do VS Code vai no <html lang> para o webview escolher os textos', () => {
    const { context } = fakeContext();
    const provider = registerPropertiesView(context, new DiagramEditorStore());
    const wv = createFakeWebviewView();
    provider.resolveWebviewView(wv.view);
    expect(wv.view.webview.html).toContain('<html lang="en">');
  });

  it('seleção no diagrama atualiza a view e edição na view aplica apply_patch no documento ativo', async () => {
    const { context } = fakeContext();
    const store = new DiagramEditorStore();
    const provider = registerPropertiesView(context, store);
    const wv = createFakeWebviewView();
    provider.resolveWebviewView(wv.view);

    const doc = registerDoc('file:///ws/a.dbml', 'Table users {\n  id int [pk]\n}\n', 1);
    const editorId = store.register('file:///ws/a.dbml');
    store.setActive(editorId);

    await wv.send({ command: DIAGRAM_COMMAND.READY });
    expect(wv.posted[wv.posted.length - 1]).toEqual({
      type: DIAGRAM_EVENT.PROPERTIES_STATE,
      documentId: 'file:///ws/a.dbml',
      version: 1,
      source: 'Table users {\n  id int [pk]\n}\n',
      selection: null,
    });

    // Seleção muda no diagrama -> Properties recebe a nova seleção
    store.setSelection(editorId, { kind: ELEMENT_KIND.TABLE, name: 'users' });
    await new Promise((r) => setImmediate(r));
    expect(wv.posted[wv.posted.length - 1]).toMatchObject({
      type: DIAGRAM_EVENT.PROPERTIES_STATE,
      documentId: 'file:///ws/a.dbml',
      selection: { kind: ELEMENT_KIND.TABLE, name: 'users' },
    });

    // Edição na view -> aplica WorkspaceEdit no documento ativo e devolve result com nova versão
    let appliedEdit: WorkspaceEdit | undefined;
    mockState.afterApplyEdit = (edit) => {
      appliedEdit = edit;
      doc.version++;
    };
    await wv.send({
      command: DIAGRAM_COMMAND.APPLY_PATCH,
      id: 42,
      base_version: 1,
      patch: {
        range: { start: { line: 0, character: 6 }, end: { line: 0, character: 11 } },
        new_text: 'accounts',
        expected_source: doc.getText(),
      },
    });
    expect(appliedEdit).toBeDefined();
    expect(appliedEdit!.replacements[0].uri.toString()).toBe('file:///ws/a.dbml');
    expect(appliedEdit!.replacements[0].text).toBe('accounts');
    expect(wv.posted).toContainEqual({ type: DIAGRAM_EVENT.RESULT, id: 42, version: 2 });
  });

  describe('apply_patch compartilhado com o diagrama (hostCommands)', () => {
    const patchOf = (expected: string) => ({
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
      new_text: 'X',
      expected_source: expected,
    });
    const open = async () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      const provider = registerPropertiesView(context, store);
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);
      const doc = registerDoc('file:///ws/a.dbml', 'abc', 1);
      store.setActive(store.register('file:///ws/a.dbml'));
      wv.posted.length = 0;
      return { wv, doc };
    };

    it('edição recusada pelo editor avisa o usuário uma vez e responde erro', async () => {
      const { wv } = await open();
      mockState.applyEditResult = false;
      await wv.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 1, base_version: 1, patch: patchOf('abc') });
      await wv.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 2, base_version: 1, patch: patchOf('abc') });
      expect(mockState.messages.warnings).toHaveLength(1);
      expect(mockState.messages.warnings[0].message).toContain('a.dbml');
      expect(wv.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 1)).toMatchObject({ error: 'Could not apply edit' });
    });

    it('versão velha: nada é aplicado, a view recebe o estado atual e o erro', async () => {
      const { wv, doc } = await open();
      doc.version = 4;
      let applied = false;
      mockState.afterApplyEdit = () => void (applied = true);
      await wv.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 3, base_version: 1, patch: patchOf('abc') });
      expect(applied).toBe(false);
      expect(wv.posted).toContainEqual(expect.objectContaining({ type: DIAGRAM_EVENT.PROPERTIES_STATE, version: 4, source: 'abc' }));
      expect(wv.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 3)).toMatchObject({ error: expect.stringMatching(/version/) });
      expect(mockState.messages.warnings).toHaveLength(0);
    });

    it('sem diagrama ativo responde erro', async () => {
      const { context } = fakeContext();
      const provider = registerPropertiesView(context, new DiagramEditorStore());
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);
      await wv.send({ command: DIAGRAM_COMMAND.APPLY_PATCH, id: 4, base_version: 1, patch: patchOf('abc') });
      expect(wv.posted.find((m) => m.type === DIAGRAM_EVENT.RESULT && m.id === 4)).toMatchObject({ error: 'No active diagram' });
    });
  });

  it('com dois diagramas abertos, a view segue sempre o ativo', async () => {
    const { context } = fakeContext();
    const store = new DiagramEditorStore();
    const provider = registerPropertiesView(context, store);
    const wv = createFakeWebviewView();
    provider.resolveWebviewView(wv.view);

    registerDoc('file:///ws/a.dbml', 'Table a { id int }', 1);
    registerDoc('file:///ws/b.dbml', 'Table b { id int }', 3);
    const eA = store.register('file:///ws/a.dbml');
    const eB = store.register('file:///ws/b.dbml');
    store.setSelection(eA, { kind: ELEMENT_KIND.TABLE, name: 'a' });
    store.setSelection(eB, { kind: ELEMENT_KIND.TABLE, name: 'b' });

    store.setActive(eA);
    await new Promise((r) => setImmediate(r));
    expect(wv.posted[wv.posted.length - 1]).toMatchObject({
      type: DIAGRAM_EVENT.PROPERTIES_STATE,
      documentId: 'file:///ws/a.dbml',
      source: 'Table a { id int }',
      selection: { kind: ELEMENT_KIND.TABLE, name: 'a' },
    });

    store.setActive(eB);
    await new Promise((r) => setImmediate(r));
    expect(wv.posted[wv.posted.length - 1]).toMatchObject({
      type: DIAGRAM_EVENT.PROPERTIES_STATE,
      documentId: 'file:///ws/b.dbml',
      version: 3,
      source: 'Table b { id int }',
      selection: { kind: ELEMENT_KIND.TABLE, name: 'b' },
    });

    // Fecha o ativo -> volta para estado vazio (documentId: null)
    store.unregister(eB);
    await new Promise((r) => setImmediate(r));
    expect(wv.posted[wv.posted.length - 1]).toEqual({
      type: DIAGRAM_EVENT.PROPERTIES_STATE,
      documentId: null,
      version: 0,
      source: '',
      selection: null,
    });
  });

  it('ações do estado vazio (Nova tabela e Importar SQL DDL) disparam os comandos nativos', async () => {
    const { context } = fakeContext();
    const store = new DiagramEditorStore();
    const provider = registerPropertiesView(context, store);
    const wv = createFakeWebviewView();
    provider.resolveWebviewView(wv.view);

    await wv.send({ command: DIAGRAM_COMMAND.NEW_TABLE });
    await wv.send({ command: DIAGRAM_COMMAND.IMPORT_SQL });
    expect(mockState.executed).toContainEqual({ command: TREE_COMMAND.NEW_TABLE, args: [] });
    expect(mockState.executed).toContainEqual({ command: NATIVE_FLOW_COMMAND.IMPORT_SQL, args: [] });
  });

  describe('revelar a view ao selecionar (sem roubar o foco)', () => {
    const select = (store: DiagramEditorStore, kind: ElementKind = ELEMENT_KIND.TABLE, name = 'users') => {
      registerDoc('file:///ws/a.dbml', 'Table users { id int }', 1);
      const editorId = store.register('file:///ws/a.dbml');
      store.setActive(editorId);
      store.setFocused(editorId, true);
      store.setSelection(editorId, { kind, name });
    };

    it('com a view já criada, mostra com preserveFocus', () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      const provider = registerPropertiesView(context, store);
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);

      select(store);
      expect(wv.shown).toEqual([true]);
      expect(mockState.executed).toHaveLength(0);
    });

    it('seleção vazia não revela a view', async () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      const provider = registerPropertiesView(context, store);
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);

      select(store);
      wv.shown.length = 0;
      store.setSelection(store.active!.editorId, null);
      expect(wv.shown).toEqual([]);
    });

    it('com a view ainda não criada (container fechado), abre pelo comando focus e devolve o foco ao editor', async () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      registerPropertiesView(context, store);

      select(store);
      await new Promise((r) => setImmediate(r));
      expect(mockState.executed.map((c) => c.command)).toEqual([
        BUILTIN_COMMAND.focusView(VIEW_ID.PROPERTIES),
        BUILTIN_COMMAND.FOCUS_ACTIVE_EDITOR_GROUP,
      ]);
    });

    it('só revela na primeira seleção de cada diagrama (não briga com o Chat na Secondary Sidebar)', () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      const provider = registerPropertiesView(context, store);
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);

      select(store);
      const first = store.active!.editorId;
      store.setSelection(first, { kind: ELEMENT_KIND.TABLE, name: 'orders' });
      store.setSelection(first, { kind: ELEMENT_KIND.TABLE, name: 'items' });
      expect(wv.shown).toEqual([true]);

      const second = store.register('file:///ws/b.dbml');
      store.setActive(second);
      store.setFocused(second, true);
      store.setSelection(second, { kind: ELEMENT_KIND.TABLE, name: 'x' });
      expect(wv.shown).toEqual([true, true]);
    });

    it('seleção que veio do reveal da árvore (eco do host) não revela e não gasta a "primeira vez"', () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      const provider = registerPropertiesView(context, store);
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);

      registerDoc('file:///ws/a.dbml', 'Table users { id int }', 1);
      const id = store.register('file:///ws/a.dbml');
      store.setActive(id);
      store.setFocused(id, true);
      store.expectSelectionEcho(id, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      expect(wv.shown).toEqual([]);

      store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'orders' });
      expect(wv.shown).toEqual([true]);
    });

    it('com o editor sem foco (ex.: o usuário está no Chat) não revela nem mexe no foco', async () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      registerPropertiesView(context, store);

      registerDoc('file:///ws/a.dbml', 'Table users { id int }', 1);
      const id = store.register('file:///ws/a.dbml');
      store.setActive(id);
      store.setSelection(id, { kind: ELEMENT_KIND.TABLE, name: 'users' });
      await new Promise((r) => setImmediate(r));
      expect(mockState.executed).toEqual([]);
    });

    it('mudar a seleção de outro editor que não é o ativo não revela', () => {
      const { context } = fakeContext();
      const store = new DiagramEditorStore();
      const provider = registerPropertiesView(context, store);
      const wv = createFakeWebviewView();
      provider.resolveWebviewView(wv.view);

      const active = store.register('file:///ws/a.dbml');
      const other = store.register('file:///ws/b.dbml');
      store.setActive(active);
      store.setSelection(other, { kind: ELEMENT_KIND.TABLE, name: 'x' });
      expect(wv.shown).toEqual([]);
    });
  });
});
