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

/** Simula o VS Code: `openWith` para o diagrama cria a aba do diagrama e a torna a ativa do grupo. */
function diagramOpensOnCommand(): void {
  mockState.onExecute = (command, args) => {
    if (command !== COMMAND_ID.OPEN_WITH) return;
    const tab = { input: new TabInputCustom(args[0] as Uri, DIAGRAM_EDITOR_VIEW_TYPE) };
    mockState.tabGroups[0].tabs.push(tab);
    mockState.tabGroups[0].activeTab = tab;
  };
}

const fireTabChange = (): Promise<unknown> => Promise.all(mockState.tabListeners.map((l) => l()));

function start() {
  diagramOpensOnCommand();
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

  it('depois de fechar todas as abas do documento, um novo "abrir" mostra o diagrama de novo', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();
    mockState.tabGroups = [];
    mockState.activeTextEditor = undefined;
    await fireTabChange();
    await openText();
    expect(openWithCalls()).toHaveLength(2);
  });

  it('fechar só o diagrama (o texto continua aberto) não libera uma nova abertura', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();
    const text = { input: new TabInputText(DBML) };
    mockState.tabGroups = [{ tabs: [text], activeTab: text }];
    await fireTabChange();
    await openText();
    expect(openWithCalls()).toHaveLength(1);
  });

  it('fechar a aba de texto, com o diagrama ainda aberto, não libera uma nova abertura', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();
    const diagram = { input: new TabInputCustom(DBML, DIAGRAM_EDITOR_VIEW_TYPE) };
    mockState.tabGroups = [{ tabs: [diagram], activeTab: diagram }];
    await fireTabChange();
    await openText();
    expect(openWithCalls()).toHaveLength(1);
  });

  it('o controle "uma vez por documento" não depende de onDidCloseTextDocument (documento fechado com abas abertas não o reinicia)', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    expect(mockState.closeListeners).toEqual([]);
  });

  it('aba de texto em preview: não abre o diagrama (substituiria o preview) e abre quando a aba é fixada', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    const preview = { input: new TabInputText(DBML), isPreview: true };
    mockState.tabGroups = [{ tabs: [preview], activeTab: preview }];
    mockState.activeTextEditor = editorFor(DBML);
    await Promise.all(mockState.activeEditorListeners.map((l) => l(mockState.activeTextEditor)));
    expect(openWithCalls()).toEqual([]);

    preview.isPreview = false;
    await fireTabChange();
    expect(openWithCalls()).toHaveLength(1);
  });

  it('se o usuário já trocou de aba enquanto o diagrama abria, não devolve o foco ao texto', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    mockState.onExecute = (command) => {
      if (command !== COMMAND_ID.OPEN_WITH) return;
      const other = { input: new TabInputText(Uri.parse('file:///work/outro.ts')) };
      mockState.tabGroups[0].tabs.push(other);
      mockState.tabGroups[0].activeTab = other;
    };
    await openText();
    expect(openWithCalls()).toHaveLength(1);
    expect(mockState.textDocumentShows).toEqual([]);
  });

  it('se o diagrama é a aba ativa, devolve o foco ao texto', async () => {
    setMode(DEFAULT_EDITOR_MODE.BOTH);
    start();
    await openText();
    expect(mockState.textDocumentShows).toHaveLength(1);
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
    expect(mockState.tabListeners).toEqual([]);
  });
});
