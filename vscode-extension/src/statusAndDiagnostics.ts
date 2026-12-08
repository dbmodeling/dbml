import * as vscode from 'vscode';
import { DIAGRAM_EVENT, type ZoomValue } from '../shared/protocol.js';
import {
  COMMAND_ID,
  DEFAULT_TEXT_EDITOR_ID,
  STATUS_BAR_PRIORITY,
  STATUS_BAR_TEXT,
  ZOOM_PERCENT_FACTOR,
  ZOOM_PICK_ITEMS,
  ZOOM_PICK_PLACEHOLDER,
} from './constants.js';
import type { DbmlCustomEditorProvider } from './customEditor.js';
import type { DiagramEditorStore } from './diagramStore.js';

interface ZoomPickItem extends vscode.QuickPickItem {
  value: ZoomValue;
}

/** Quantidade de erros (severidade `Error`) que o diagrama publicou para o documento. */
function countErrors(provider: DbmlCustomEditorProvider, documentId: string): number {
  const list = provider.diagnostics?.get(vscode.Uri.parse(documentId)) ?? [];
  return list.filter((d) => d.severity === vscode.DiagnosticSeverity.Error).length;
}

/**
 * Texto ao lado, Problems e status bar do editor de diagrama (ticket 09).
 * - Os diagnósticos já chegam do diagrama para `provider.diagnostics` (limpos ao fechar o documento);
 * - os itens de validade, contagem e zoom aparecem só com um diagrama ativo;
 * - o atalho "DB Modeling" aparece só sem diagrama ativo.
 */
export function registerStatusAndDiagnostics(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  provider: DbmlCustomEditorProvider
): void {
  const left = vscode.StatusBarAlignment.Left;

  const launcher = vscode.window.createStatusBarItem(left, STATUS_BAR_PRIORITY.LAUNCHER);
  launcher.text = STATUS_BAR_TEXT.LAUNCHER;
  launcher.tooltip = STATUS_BAR_TEXT.LAUNCHER_TOOLTIP;
  launcher.command = COMMAND_ID.OPEN_WORKBENCH;

  const validity = vscode.window.createStatusBarItem(left, STATUS_BAR_PRIORITY.VALIDITY);
  validity.command = COMMAND_ID.SHOW_PROBLEMS;

  const counts = vscode.window.createStatusBarItem(left, STATUS_BAR_PRIORITY.COUNTS);
  counts.tooltip = STATUS_BAR_TEXT.COUNTS_TOOLTIP;

  const zoom = vscode.window.createStatusBarItem(left, STATUS_BAR_PRIORITY.ZOOM);
  zoom.tooltip = STATUS_BAR_TEXT.ZOOM_TOOLTIP;
  zoom.command = COMMAND_ID.SET_ZOOM;

  const render = (): void => {
    const active = store.active;
    if (!active) {
      validity.hide();
      counts.hide();
      zoom.hide();
      launcher.show();
      return;
    }
    launcher.hide();

    const errors = countErrors(provider, active.documentId);
    validity.text = errors === 0 ? STATUS_BAR_TEXT.VALID : STATUS_BAR_TEXT.invalid(errors);
    validity.tooltip = errors === 0 ? STATUS_BAR_TEXT.VALID_TOOLTIP : STATUS_BAR_TEXT.invalidTooltip(errors);
    validity.show();

    // Contagem e zoom só existem depois do primeiro `status` do diagrama.
    if (active.status) {
      counts.text = STATUS_BAR_TEXT.counts(active.status.tables, active.status.refs);
      zoom.text = STATUS_BAR_TEXT.zoom(Math.round(active.status.zoom * ZOOM_PERCENT_FACTOR));
      counts.show();
      zoom.show();
    } else {
      counts.hide();
      zoom.hide();
    }
  };

  const openTextBeside = async (): Promise<void> => {
    const active = store.active;
    if (!active) return;
    await vscode.commands.executeCommand(
      COMMAND_ID.OPEN_WITH,
      vscode.Uri.parse(active.documentId),
      DEFAULT_TEXT_EDITOR_ID,
      vscode.ViewColumn.Beside
    );
  };

  const pickZoom = async (): Promise<void> => {
    const active = store.active;
    if (!active) return;
    const picked = await vscode.window.showQuickPick<ZoomPickItem>(
      ZOOM_PICK_ITEMS.map((item) => ({ ...item })),
      { placeHolder: ZOOM_PICK_PLACEHOLDER }
    );
    if (!picked) return;
    await provider.postToEditor(active.editorId, { type: DIAGRAM_EVENT.SET_ZOOM, value: picked.value });
  };

  context.subscriptions.push(
    launcher,
    validity,
    counts,
    zoom,
    store.onDidChange(render),
    vscode.languages.onDidChangeDiagnostics(render),
    vscode.commands.registerCommand(COMMAND_ID.OPEN_TEXT_BESIDE, openTextBeside),
    vscode.commands.registerCommand(COMMAND_ID.SET_ZOOM, pickZoom)
  );
  render();
}
