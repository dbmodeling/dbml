import * as vscode from 'vscode';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { STORE_CHANGE, type DiagramEditorStore } from './diagramStore.js';

const isDiagramInput = (input: unknown): boolean =>
  input instanceof vscode.TabInputCustom && input.viewType === DbmlCustomEditorProvider.viewType;

/**
 * Mantém o diagrama "ativo" no `DiagramEditorStore` enquanto o foco passa para as views da extensão
 * (Properties, Schema, Explorer...). O `WebviewPanel.active` vira `false` assim que outra webview ou view
 * ganha o foco, então ele não serve para limpar o diagrama ativo; o que importa é a aba ativa do grupo.
 *
 * Regra: o diagrama ativo é o "documento com diagrama aberto".
 * - aba ativa é um diagrama: quem manda é o `WebviewPanel.active` do editor customizado (não mexe aqui);
 * - aba ativa é o texto de um `.dbml` cujo diagrama está aberto (modo "both"): esse diagrama passa a ser
 *   (ou continua sendo) o ativo, para Schema/Relationships/Problems/Properties não esvaziarem;
 * - aba ativa é outro documento/editor sem diagrama aberto: limpa o ativo;
 * - aba sem `input` (Settings, Welcome e afins) ou nenhuma aba: não muda o ativo.
 *
 * O fechamento do diagrama já limpa o ativo em `DiagramEditorStore.unregister`.
 */
export function registerActiveDiagramTracking(context: vscode.ExtensionContext, store: DiagramEditorStore): void {
  const evaluate = (): void => {
    const input = vscode.window.tabGroups.activeTabGroup?.activeTab?.input;
    if (input === undefined || isDiagramInput(input)) return;
    const owner = input instanceof vscode.TabInputText ? store.findByDocument(input.uri.toString()) : undefined;
    store.setActive(owner?.editorId);
  };
  context.subscriptions.push(
    vscode.window.tabGroups.onDidChangeTabs(evaluate),
    vscode.window.tabGroups.onDidChangeTabGroups(evaluate),
    // Diagrama aberto em segundo plano (`preserveFocus`) com o texto ativo: já vira o ativo.
    store.onDidChange((change) => {
      if (change.kind === STORE_CHANGE.OPENED) evaluate();
    })
  );
}
