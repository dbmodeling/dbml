import { beforeEach, describe, expect, it } from 'vitest';
import { DIAGRAM_COMMAND, ELEMENT_KIND } from '../shared/protocol.js';
import { registerActiveDiagramTracking } from './activeDiagram.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { fakeContext, openEditor } from './test/harness.js';
import { mockState, resetMock, setActiveTab, TabInputCustom, TabInputText, Uri } from './test/vscode-mock.js';
import { DiagramEditorStore } from './diagramStore.js';

const DOC = Uri.file('/ws/schema.dbml');

async function setup() {
  const store = new DiagramEditorStore();
  const h = await openEditor(DbmlCustomEditorProvider, { store });
  const { context } = fakeContext();
  registerActiveDiagramTracking(context, store);
  await h.send({ command: DIAGRAM_COMMAND.SELECTION_CHANGED, selection: { kind: ELEMENT_KIND.TABLE, name: 'a' } });
  return { h, store };
}

beforeEach(() => resetMock());

describe('diagrama ativo e foco (bug: Properties vazio ao clicar numa tabela)', () => {
  it('o diagrama perder o foco para outra view (Properties, Explorer) mantém o diagrama e a seleção ativos', async () => {
    const { h, store } = await setup();
    h.setPanelActive(false);
    expect(store.active?.documentId).toBe(DOC.toString());
    expect(store.active?.selection).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'a' });
  });

  it('voltar o foco ao diagrama continua com o mesmo diagrama ativo', async () => {
    const { h, store } = await setup();
    h.setPanelActive(false);
    h.setPanelActive(true);
    expect(store.active?.documentId).toBe(DOC.toString());
  });

  it('outro editor de texto virar o ativo limpa o diagrama ativo', async () => {
    const { store } = await setup();
    setActiveTab(new TabInputText(Uri.file('/ws/outro.ts')));
    expect(store.active).toBeUndefined();
  });

  it('outro editor customizado (que não é o diagrama) também limpa', async () => {
    const { store } = await setup();
    setActiveTab(new TabInputCustom(Uri.file('/ws/x.png'), 'imagePreview.previewEditor'));
    expect(store.active).toBeUndefined();
  });

  it('a aba ativa continuar sendo um diagrama não limpa', async () => {
    const { store } = await setup();
    setActiveTab(new TabInputCustom(DOC, DbmlCustomEditorProvider.viewType));
    expect(store.active?.documentId).toBe(DOC.toString());
  });

  it('sem aba ativa (nada aberto no grupo) não mexe no diagrama ativo', async () => {
    const { store } = await setup();
    setActiveTab(undefined);
    expect(store.active?.documentId).toBe(DOC.toString());
  });

  it('fechar o diagrama limpa o ativo', async () => {
    const { h, store } = await setup();
    h.disposePanel();
    expect(store.active).toBeUndefined();
  });

  it('a assinatura vai para context.subscriptions (e some ao descartar)', async () => {
    const store = new DiagramEditorStore();
    const { context } = fakeContext();
    registerActiveDiagramTracking(context, store);
    expect(context.subscriptions.length).toBeGreaterThan(0);
    context.subscriptions.forEach((d) => d.dispose());
    expect(mockState.tabListeners).toHaveLength(0);
  });
});
