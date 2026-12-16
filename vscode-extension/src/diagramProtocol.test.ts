import { beforeEach, describe, expect, it } from 'vitest';
import {
  DIAGRAM_COMMAND,
  DIAGRAM_EVENT,
  ELEMENT_KIND,
  parseHostMessage,
  ZOOM_FIT,
  type DiagramOutline,
} from '../shared/protocol.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { DiagramEditorStore, STORE_CHANGE, type StoreChange } from './diagramStore.js';
import { parseDiagramMessage } from './messages.js';
import { openEditor } from './test/harness.js';
import { mockState, resetMock, Uri } from './test/vscode-mock.js';

beforeEach(() => resetMock());

const outline: DiagramOutline = {
  groups: [{ name: 'core', tables: ['users'] }],
  tables: [{ name: 'users', group: 'core', columns: [{ name: 'id', type: 'int', pk: true }] }],
  enums: [{ name: 'status', values: ['on', 'off'] }],
  refs: [{ from: { table: 'orders', columns: ['user_id'] }, to: { table: 'users', columns: ['id'] }, relation: '>' }],
};

const nativeEditor = (opts: Parameters<typeof openEditor>[1] = {}) =>
  openEditor(DbmlCustomEditorProvider, opts);

const patchFor = (version: number, from: string, to: string, ch: number) => ({
  command: DIAGRAM_COMMAND.APPLY_PATCH,
  id: ch + 100,
  base_version: version,
  patch: {
    range: { start: { line: 0, character: ch }, end: { line: 0, character: ch + 1 } },
    new_text: to,
    expected_source: from,
  },
});

describe('host NATIVE: ready -> init', () => {
  it('responde ready com init (texto + sidecar de layout)', async () => {
    mockState.files.set(
      'file:///ws/schema.dbml.layout.json',
      new TextEncoder().encode(JSON.stringify({ positions: { users: { x: 1, y: 2 } } }))
    );
    const h = await nativeEditor({ text: 'Table users {}' });
    await h.send({ command: DIAGRAM_COMMAND.READY });

    const init = h.posted.find((m) => m.type === DIAGRAM_EVENT.INIT);
    expect(init).toMatchObject({
      documentId: 'file:///ws/schema.dbml',
      source: 'Table users {}',
      saved: true,
      version: 1,
      layout: { positions: { users: { x: 1, y: 2 } } },
    });
    expect(parseHostMessage(init)).not.toBeNull();
    expect(h.posted.some((m) => m.type === DIAGRAM_EVENT.UPDATE)).toBe(false);
  });
});

describe('host NATIVE: estado por editor', () => {
  it('outline atualiza o store do editor', async () => {
    const h = await nativeEditor();
    await h.send({ command: DIAGRAM_COMMAND.OUTLINE, ...outline });
    const state = h.store.active;
    expect(state?.outline).toEqual(outline);
    expect(state?.documentId).toBe('file:///ws/schema.dbml');
  });

  it('guarda seleção (inclusive null) e status', async () => {
    const h = await nativeEditor();
    const active = () => h.store.active!;
    await h.send({ command: DIAGRAM_COMMAND.SELECTION_CHANGED, selection: { kind: ELEMENT_KIND.TABLE, name: 'users' } });
    expect(active().selection).toEqual({ kind: 'table', name: 'users' });
    await h.send({ command: DIAGRAM_COMMAND.SELECTION_CHANGED, selection: null });
    expect(active().selection).toBeNull();
    await h.send({ command: DIAGRAM_COMMAND.STATUS, tables: 3, refs: 2, zoom: 1.5 });
    expect(active().status).toEqual({ tables: 3, refs: 2, zoom: 1.5 });
  });

  it('notifica assinantes e acompanha foco e fechamento do painel', async () => {
    const store = new DiagramEditorStore();
    const changes: StoreChange[] = [];
    store.onDidChange((c) => changes.push(c));
    const h = await nativeEditor({ store });
    expect(store.active?.documentId).toBe('file:///ws/schema.dbml');

    await h.send({ command: DIAGRAM_COMMAND.OUTLINE, ...outline });
    expect(changes.map((c) => c.kind)).toContain(STORE_CHANGE.OUTLINE);

    // Perder o foco (ex.: clicar na view Properties) não larga o diagrama ativo: o Properties precisa dele.
    h.setPanelActive(false);
    expect(store.active?.documentId).toBe('file:///ws/schema.dbml');
    h.setPanelActive(true);
    expect(store.active).toBeDefined();

    h.disposePanel();
    expect(store.active).toBeUndefined();
    expect(changes.at(-1)?.kind).toBe(STORE_CHANGE.ACTIVE);
    expect(changes.some((c) => c.kind === STORE_CHANGE.CLOSED)).toBe(true);
  });

  it('dois editores do mesmo documento têm estados separados', async () => {
    const store = new DiagramEditorStore();
    const a = await nativeEditor({ store });
    const b = await nativeEditor({ store });
    await b.send({ command: DIAGRAM_COMMAND.STATUS, tables: 1, refs: 0, zoom: 1 });
    expect(store.active?.status).toEqual({ tables: 1, refs: 0, zoom: 1 });
    a.setPanelActive(true);
    expect(store.active?.status).toBeNull();
  });

  it('outline inválido é descartado e registrado, sem alterar o store', async () => {
    const h = await nativeEditor();
    await h.send({ command: DIAGRAM_COMMAND.OUTLINE, groups: 'x', tables: [], enums: [], refs: [] });
    expect(h.store.active?.outline).toBeNull();
    expect(h.logLines.join('\n')).toMatch(/outline/);
  });
});

describe('host NATIVE: fila serializada e mensagens desconhecidas', () => {
  it('patches em sequência rápida são aplicados na ordem de chegada', async () => {
    const h = await nativeEditor({ text: 'abc' });
    // o documento falso aplica cada edit no texto de verdade (uma linha) e sobe a versão
    mockState.afterApplyEdit = (edit) => {
      const r = edit.replacements[0];
      h.document.text = h.document.text.slice(0, r.range.start.character) + r.text + h.document.text.slice(r.range.end.character);
      h.document.version++;
    };
    // cada patch parte do estado resultante do anterior, enviados sem esperar entre eles
    const sends = [
      h.send(patchFor(1, 'abc', 'X', 0)),
      h.send(patchFor(2, 'Xbc', 'Y', 1)),
      h.send(patchFor(3, 'XYc', 'Z', 2)),
    ];
    await Promise.all(sends);
    expect(h.document.text).toBe('XYZ');
    const results = h.posted.filter((m) => m.type === DIAGRAM_EVENT.RESULT);
    expect(results.map((r) => r.id)).toEqual([100, 101, 102]);
    expect(results.map((r) => r.version)).toEqual([2, 3, 4]);
    expect(results.every((r) => r.error === undefined)).toBe(true);
  });

  it('tipo desconhecido é ignorado e registrado no canal de saída, sem lançar', async () => {
    const h = await nativeEditor();
    await expect(h.send({ command: 'inexistente' })).resolves.toBeUndefined();
    await expect(h.send({ command: 'introspect', request: {} })).resolves.toBeUndefined();
    await expect(h.send('lixo')).resolves.toBeUndefined();
    expect(h.logLines.join('\n')).toContain('inexistente');
    expect(h.logLines.length).toBeGreaterThanOrEqual(3);
    expect(h.posted).toEqual([]);
  });

  it('comandos exclusivos do workbench antigo não valem no modo NATIVE', () => {
    for (const command of ['save_session', 'git_base', 'acp_command', 'open_file', 'new_file', 'check_cli']) {
      expect(parseDiagramMessage({ command }).ok).toBe(false);
    }
  });
});

describe('save_layout no modo NATIVE', () => {
  it('grava o sidecar e confirma com result', async () => {
    const h = await nativeEditor();
    await h.send({ command: DIAGRAM_COMMAND.SAVE_LAYOUT, id: 5, layout: { positions: {} } });
    expect(h.posted).toContainEqual({ type: DIAGRAM_EVENT.RESULT, id: 5 });
    expect(mockState.files.has(Uri.file('/ws/schema.dbml.layout.json').toString())).toBe(true);
  });
});

describe('host NATIVE: externalChange', () => {
  it('edição de texto fora do diagrama chega como externalChange', async () => {
    const h = await nativeEditor({ text: 'abc' });
    await h.send({ command: DIAGRAM_COMMAND.READY });
    h.posted.length = 0;
    h.document.text = 'abcd';
    h.document.version = 2;
    const event = { document: h.document, contentChanges: [{ rangeOffset: 3, rangeLength: 0, text: 'd' }] };
    mockState.textListeners.forEach((l) => l(event as never));
    await new Promise((r) => setTimeout(r, 150));
    expect(h.posted).toHaveLength(1);
    expect(h.posted[0]).toMatchObject({ type: DIAGRAM_EVENT.EXTERNAL_CHANGE, source: 'abcd', version: 2 });
    expect(parseHostMessage(h.posted[0])).not.toBeNull();
  });
});

describe('parseHostMessage', () => {
  it('aceita as mensagens do host ao diagrama', () => {
    expect(parseHostMessage({ type: DIAGRAM_EVENT.RUN_ACTION, id: 'Relayout' })).toEqual({ type: 'run_action', id: 'Relayout' });
    expect(parseHostMessage({ type: DIAGRAM_EVENT.REVEAL, kind: 'enum', name: 'status' })).toEqual({
      type: 'reveal',
      kind: 'enum',
      name: 'status',
    });
    expect(parseHostMessage({ type: DIAGRAM_EVENT.SET_ZOOM, value: ZOOM_FIT })).toEqual({ type: 'set_zoom', value: 'fit' });
    expect(parseHostMessage({ type: DIAGRAM_EVENT.SET_ZOOM, value: 2 })).toEqual({ type: 'set_zoom', value: 2 });
    expect(parseHostMessage({ type: DIAGRAM_EVENT.CLIPBOARD_TEXT, id: -3, text: 'Table a {}' })).toEqual({
      type: 'clipboard_text',
      id: -3,
      text: 'Table a {}',
    });
  });

  it('clipboard_text sem id ou sem texto é rejeitado', () => {
    expect(parseHostMessage({ type: DIAGRAM_EVENT.CLIPBOARD_TEXT, text: 'x' })).toBeNull();
    expect(parseHostMessage({ type: DIAGRAM_EVENT.CLIPBOARD_TEXT, id: 1 })).toBeNull();
  });

  it('collab_layout leva os grupos da sala e descarta valor que não é objeto', () => {
    const groups = { core: { collapsed: true } };
    expect(parseHostMessage({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: {}, groups })).toEqual({ type: 'collab_layout', tables: {}, groups });
    expect(parseHostMessage({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: {}, groups: [] })).toEqual({ type: 'collab_layout', tables: {} });
    expect(parseHostMessage({ type: DIAGRAM_EVENT.COLLAB_LAYOUT, tables: {} })).toEqual({ type: 'collab_layout', tables: {} });
  });

  it('rejeita tipo desconhecido e formato inválido', () => {
    for (const raw of [null, 'x', {}, { type: 'nope' }, { type: DIAGRAM_EVENT.REVEAL, kind: 'x', name: 'a' }, { type: DIAGRAM_EVENT.SET_ZOOM, value: 'big' }, { type: DIAGRAM_EVENT.INIT }]) {
      expect(parseHostMessage(raw)).toBeNull();
    }
  });
});
