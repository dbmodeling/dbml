import * as vscode from 'vscode';
import { DbmlCustomEditorProvider } from './customEditor.js';
import type { DiagramEditorStore } from './diagramStore.js';

/** A aba ativa do grupo ativo é um diagrama DB Modeling? `undefined` quando não há aba nenhuma. */
function activeTabIsDiagram(): boolean | undefined {
  const input = vscode.window.tabGroups.activeTabGroup?.activeTab?.input;
  if (input === undefined) return undefined;
  return input instanceof vscode.TabInputCustom && input.viewType === DbmlCustomEditorProvider.viewType;
}

/**
 * Mantém o diagrama "ativo" no `DiagramEditorStore` enquanto o foco passa para as views da extensão
 * (Properties, Schema, Explorer...). O `WebviewPanel.active` vira `false` assim que outra webview ou view
 * ganha o foco, então ele não serve para limpar o diagrama ativo; o que importa é outro editor assumir a aba
 * ativa. O fechamento do diagrama já limpa o ativo em `DiagramEditorStore.unregister`.
 */
export function registerActiveDiagramTracking(context: vscode.ExtensionContext, store: DiagramEditorStore): void {
  const onTabsChange = (): void => {
    if (store.active && activeTabIsDiagram() === false) store.setActive(undefined);
  };
  context.subscriptions.push(
    vscode.window.tabGroups.onDidChangeTabs(onTabsChange),
    vscode.window.tabGroups.onDidChangeTabGroups(onTabsChange)
  );
}
