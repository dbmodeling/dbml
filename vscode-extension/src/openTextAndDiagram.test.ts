import { beforeEach, describe, expect, it } from 'vitest';
import { COMMAND_ID, DEFAULT_EDITOR_MODE, DIAGRAM_EDITOR_VIEW_TYPE } from './constants.js';
import { registerOpenTextAndDiagram } from './openTextAndDiagram.js';
import { mockState, resetMock, TabInputCustom, TabInputText, TabInputTextDiff, Uri } from './test/vscode-mock.js';

const DBML = Uri.parse('file:///work/shop.dbml');
const COLUMN = 2;

const editorFor = (uri: Uri) => ({ document: { uri }, viewColumn: COLUMN });

function setMode(mode: string): void {
  mockState.config['dbmodeling.defaultEditor'] = { defaultValue: DEFAULT_EDITOR_MODE.TEXT, globalValue: mode };
}

function start() {
  const context = { subscriptions: [] as Array<{ dispose(): void }> } as any;
  registerOpenTextAndDiagram(context);
  return context;
}

/** Simula o usuário abrindo um texto: aba de texto ativa + editor de texto ativo. */
async function openText(uri: Uri = DBML, input: unknown = new TabInputText(uri)): Promise<void> {
  const tab = { input };
  mockState.tabGroups = [{ tabs: [tab], activeTab: tab }];
  mockState.activeTextEditor = editorFor(uri);
  await Promise.all(mockState.activeEditorListeners.map((l) => l(mockState.activeTextEditor)));
}

const openWithCalls = () => mockState.executed.filter((e) => e.command === COMMAND_ID.OPEN_WITH);

beforeEach(() => resetMock());

describe('abrir .dbml como duas abas (texto + diagrama)', () => {
  it('modo "both": ao abrir o texto, abre o diagrama na mesma coluna sem roubar o foco e volta para o texto', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();

    expect(openWithCalls()).toEqual([
      {
        command: COMMAND_ID.OPEN_WITH,
        args: [DBML, DIAGRAM_EDITOR_VIEW_TYPE, { viewColumn: COLUMN, preserveFocus: true, preview: false }],
      },
    ]);
    expect(mockState.textDocumentShows).toHaveLength(1);
    expect(mockState.textDocumentShows[0].options).toEqual({ viewColumn: COLUMN, preview: false });
  });

  it('já abre quando o texto já estava ativo na ativação da extensão', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    mockState.activeTextEditor = editorFor(DBML);
    const tab = { input: new TabInputText(DBML) };
    mockState.tabGroups = [{ tabs: [tab], activeTab: tab }];
    start();
    await Promise.resolve();
    await Promise.resolve();
    expect(openWithCalls()).toHaveLength(1);
  });

  it.each([DEFAULT_EDITOR_MODE.TEXT, DEFAULT_EDITOR_MODE.CANVAS])('modo "%s": não abre nada (comportamento atual)', async (mode) => {
    setMode(mode);
    start();
    await openText();
    expect(openWithCalls()).toEqual([]);
  });

  it('abre uma vez por documento: fechar o diagrama e voltar ao texto não reabre', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();
    await openText();
    expect(openWithCalls()).toHaveLength(1);
  });

  it('depois de fechar o documento, um novo "abrir" mostra o diagrama de novo', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();
    mockState.closeListeners.forEach((l) => l({ uri: DBML }));
    await openText();
    expect(openWithCalls()).toHaveLength(2);
  });

  it('se o diagrama do documento já está aberto em alguma aba, não abre outro', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    const diagram = { input: new TabInputCustom(DBML, DIAGRAM_EDITOR_VIEW_TYPE) };
    const text = { input: new TabInputText(DBML) };
    mockState.tabGroups = [{ tabs: [diagram, text], activeTab: text }];
    mockState.activeTextEditor = editorFor(DBML);
    await Promise.all(mockState.activeEditorListeners.map((l) => l(mockState.activeTextEditor)));
    expect(openWithCalls()).toEqual([]);
  });

  it('ignora outras linguagens, esquemas (git, output) e a aba de diff', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText(Uri.parse('file:///work/readme.md'));
    await openText(Uri.parse('git:///work/shop.dbml'));
    await openText(DBML, new TabInputTextDiff(DBML, DBML));
    expect(openWithCalls()).toEqual([]);
  });

  it('sem editor de texto ativo (ex.: o próprio diagrama) não faz nada', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    mockState.activeTextEditor = undefined;
    await Promise.all(mockState.activeEditorListeners.map((l) => l(undefined)));
    expect(openWithCalls()).toEqual([]);
  });

  it('o ouvinte é descartado junto com a extensão', () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    const context = start();
    context.subscriptions.forEach((d: { dispose(): void }) => d.dispose());
    expect(mockState.activeEditorListeners).toEqual([]);
  });
});
