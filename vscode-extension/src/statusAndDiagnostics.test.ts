import * as vscode from 'vscode';
import { beforeEach, describe, expect, it } from 'vitest';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, ZOOM_FIT } from '../shared/protocol.js';
import { COMMAND_ID, DEFAULT_TEXT_EDITOR_ID, STATUS_BAR_TEXT, WEBVIEW_HTML_MODE, ZOOM_PICK_ITEMS } from './constants.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { DiagramEditorStore } from './diagramStore.js';
import { registerStatusAndDiagnostics } from './statusAndDiagnostics.js';
import { fakeContext, openEditor, type Harness } from './test/harness.js';
import { mockState, resetMock, Uri, ViewColumn, type MockStatusBarItem } from './test/vscode-mock.js';

beforeEach(() => resetMock());

const range = (line: number, from: number, to: number) => ({ start: { line, character: from }, end: { line, character: to } });
const DOC_URI = 'file:///ws/schema.dbml';

/** Abre um editor NATIVE com a coleção de diagnósticos real do mock e a status bar registrada. */
async function setup() {
  const store = new DiagramEditorStore();
  const h = await openEditor(DbmlCustomEditorProvider, { htmlMode: WEBVIEW_HTML_MODE.NATIVE, store });
  const collection: any = vscode.languages.createDiagnosticCollection('dbmodeling');
  h.provider.diagnostics = collection;
  const { context } = fakeContext();
  registerStatusAndDiagnostics(context, store, h.provider);
  return { h, store, collection, context };
}

const items = () => mockState.statusItems;
const find = (predicate: (i: MockStatusBarItem) => boolean) => items().find(predicate);
const visibleTexts = () => items().filter((i) => i.visible).map((i) => i.text);

describe('DiagnosticCollection (modo NATIVE)', () => {
  it('mensagem diagnostics vira Diagnostic com range convertido e severidade', async () => {
    const { h, collection } = await setup();
    await h.send({
      command: DIAGRAM_COMMAND.DIAGNOSTICS,
      diagnostics: [
        { severity: 'error', message: 'tabela inexistente', range: range(3, 5, 12) },
        { severity: 'warning', message: 'aviso', range: range(0, 0, 1) },
      ],
    });
    const list = collection.get(h.document.uri) as unknown as Array<{ range: ReturnType<typeof range>; message: string; severity: number }>;
    expect(list).toHaveLength(2);
    expect(list[0]).toMatchObject({ message: 'tabela inexistente', severity: vscode.DiagnosticSeverity.Error });
    expect(list[0].range.start).toMatchObject({ line: 3, character: 5 });
    expect(list[0].range.end).toMatchObject({ line: 3, character: 12 });
    expect(list[1].severity).toBe(vscode.DiagnosticSeverity.Warning);
  });

  it('um novo diagnostics substitui o anterior (parse corrigido limpa os erros)', async () => {
    const { h, collection } = await setup();
    await h.send({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics: [{ severity: 'error', message: 'x', range: range(0, 0, 1) }] });
    await h.send({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics: [] });
    expect(collection.get(h.document.uri)).toEqual([]);
  });

  it('fechar o documento limpa os diagnósticos do URI', async () => {
    const { context } = fakeContext();
    const collection: any = vscode.languages.createDiagnosticCollection('dbmodeling');
    DbmlCustomEditorProvider.register(context, collection as never, { unavailableReason: undefined } as never);
    const uri = Uri.parse(DOC_URI);
    collection.set(uri, [new vscode.Diagnostic(new vscode.Range(0, 0, 0, 1), 'x')]);
    expect(collection.get(uri)).toHaveLength(1);

    mockState.closeListeners.forEach((l) => l({ uri }));
    expect(collection.get(uri)).toBeUndefined();
  });
});

describe('texto ao lado', () => {
  it('abre o documento do diagrama ativo no editor padrão em ViewColumn.Beside', async () => {
    const { h, store } = await setup();
    expect(store.active?.documentId).toBe(DOC_URI);
    await mockState.commandHandlers.get(COMMAND_ID.OPEN_TEXT_BESIDE)!();

    expect(mockState.executed).toHaveLength(1);
    const call = mockState.executed[0];
    expect(call.command).toBe(COMMAND_ID.OPEN_WITH);
    expect(String(call.args[0])).toBe(h.document.uri.toString());
    expect(call.args[1]).toBe(DEFAULT_TEXT_EDITOR_ID);
    expect(call.args[2]).toBe(ViewColumn.Beside);
  });

  it('sem diagrama ativo não faz nada', async () => {
    const { store, h } = await setup();
    h.setPanelActive(false);
    expect(store.active).toBeUndefined();
    await mockState.commandHandlers.get(COMMAND_ID.OPEN_TEXT_BESIDE)!();
    expect(mockState.executed).toHaveLength(0);
  });

  it('edição no texto reenvia externalChange (nunca init) para manter seleção e viewport', async () => {
    const { h } = await setup();
    await h.send({ command: DIAGRAM_COMMAND.READY });
    h.posted.length = 0;
    h.document.text = 'Table a {\n  id int\n  nome text\n}\n';
    h.document.version = 2;
    mockState.textListeners.forEach((l) => l({ document: h.document, contentChanges: [] } as never));
    await new Promise((r) => setTimeout(r, 150));

    expect(h.posted.map((m) => m.type)).toEqual([DIAGRAM_EVENT.EXTERNAL_CHANGE]);
    expect(h.posted[0].layout).toBeUndefined();
  });
});

describe('status bar com diagrama ativo', () => {
  const statusMessage = { command: DIAGRAM_COMMAND.STATUS, tables: 3, refs: 2, zoom: 1.5 };
  const validity = () => find((i) => i.command === COMMAND_ID.SHOW_PROBLEMS)!;
  const counts = () => find((i) => i.text.includes('tabelas'))!;
  const zoom = () => find((i) => i.command === COMMAND_ID.SET_ZOOM)!;
  const launcher = () => find((i) => i.text === STATUS_BAR_TEXT.LAUNCHER)!;

  it('mostra validade, contagens e zoom; esconde o atalho "DB Modeling"', async () => {
    const { h } = await setup();
    await h.send(statusMessage);

    expect(validity().visible).toBe(true);
    expect(validity().text).toBe('$(check) Modelo válido');
    expect(counts().text).toBe('3 tabelas · 2 refs');
    expect(zoom().text).toBe('Zoom 150%');
    expect(zoom().visible).toBe(true);
    expect(launcher().visible).toBe(false);
  });

  it('erros do documento viram "$(error) N" e voltam a "válido" quando somem', async () => {
    const { h } = await setup();
    await h.send(statusMessage);
    await h.send({
      command: DIAGRAM_COMMAND.DIAGNOSTICS,
      diagnostics: [
        { severity: 'error', message: 'ref sem tabela', range: range(5, 0, 4) },
        { severity: 'warning', message: 'só aviso', range: range(6, 0, 1) },
      ],
    });
    expect(validity().text).toBe('$(error) 1');

    await h.send({ command: DIAGRAM_COMMAND.DIAGNOSTICS, diagnostics: [] });
    expect(validity().text).toBe('$(check) Modelo válido');
  });

  it('contagem de erros considera só o documento do editor ativo', async () => {
    const { h, collection } = await setup();
    await h.send(statusMessage);
    collection.set(Uri.parse('file:///ws/outro.dbml'), [new vscode.Diagnostic(new vscode.Range(0, 0, 0, 1), 'x')]);
    expect(validity().text).toBe('$(check) Modelo válido');
  });

  it('sem editor ativo mostra só o atalho; ao voltar, mostra os itens do diagrama', async () => {
    const { h, store } = await setup();
    await h.send(statusMessage);

    h.setPanelActive(false);
    expect(store.active).toBeUndefined();
    expect(visibleTexts()).toEqual([STATUS_BAR_TEXT.LAUNCHER]);

    h.setPanelActive(true);
    expect(launcher().visible).toBe(false);
    expect(visibleTexts()).toEqual(['$(check) Modelo válido', '3 tabelas · 2 refs', 'Zoom 150%']);
  });

  it('fechar o editor ativo devolve o atalho', async () => {
    const { h } = await setup();
    await h.send(statusMessage);
    h.disposePanel();
    expect(visibleTexts()).toEqual([STATUS_BAR_TEXT.LAUNCHER]);
  });

  it('sem diagrama aberto o atalho aparece desde o início', async () => {
    const { context } = fakeContext();
    const provider = new DbmlCustomEditorProvider(context, { unavailableReason: undefined } as never);
    registerStatusAndDiagnostics(context, new DiagramEditorStore(), provider);
    expect(visibleTexts()).toEqual([STATUS_BAR_TEXT.LAUNCHER]);
    expect(launcher().command).toBe(COMMAND_ID.OPEN_WORKBENCH);
  });

  it('o item de validade abre o Problems', async () => {
    const { h } = await setup();
    await h.send(statusMessage);
    expect(validity().command).toBe('workbench.actions.view.problems');
  });
});

describe('zoom pela status bar', () => {
  const zoomMessage = { command: DIAGRAM_COMMAND.STATUS, tables: 1, refs: 0, zoom: 1 };
  const pick = (label: string) => (picked: Array<{ label: string }>) => picked.find((i) => i.label === label);

  async function openZoomPick(h: Harness, label: string) {
    await h.send(zoomMessage);
    h.posted.length = 0;
    mockState.quickPickChoose = pick(label);
    await mockState.commandHandlers.get(COMMAND_ID.SET_ZOOM)!();
  }

  it('oferece 50/75/100/150 e Ajustar', async () => {
    const { h } = await setup();
    await openZoomPick(h, '75%');
    expect(mockState.quickPickCalls[0].items.map((i: { label: string }) => i.label)).toEqual(['50%', '75%', '100%', '150%', 'Ajustar']);
    expect(ZOOM_PICK_ITEMS).toHaveLength(5);
  });

  it('escolher um percentual envia set_zoom ao diagrama ativo', async () => {
    const { h } = await setup();
    await openZoomPick(h, '75%');
    expect(h.posted).toEqual([{ type: DIAGRAM_EVENT.SET_ZOOM, value: 0.75 }]);
  });

  it('escolher Ajustar envia set_zoom "fit"', async () => {
    const { h } = await setup();
    await openZoomPick(h, 'Ajustar');
    expect(h.posted).toEqual([{ type: DIAGRAM_EVENT.SET_ZOOM, value: ZOOM_FIT }]);
  });

  it('descartar a QuickPick não envia nada', async () => {
    const { h } = await setup();
    await h.send(zoomMessage);
    h.posted.length = 0;
    mockState.quickPickChoose = () => undefined;
    await mockState.commandHandlers.get(COMMAND_ID.SET_ZOOM)!();
    expect(h.posted).toEqual([]);
  });

  it('sem diagrama ativo não abre a QuickPick', async () => {
    const { h } = await setup();
    h.setPanelActive(false);
    await mockState.commandHandlers.get(COMMAND_ID.SET_ZOOM)!();
    expect(mockState.quickPickCalls).toHaveLength(0);
  });
});
