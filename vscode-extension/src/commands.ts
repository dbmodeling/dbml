import * as vscode from 'vscode';
import { ACTION_ID, DIAGRAM_EVENT, ELEMENT_KIND, type ActionId } from '../shared/protocol.js';
import {
  BUILTIN_COMMAND,
  COMMAND_ID,
  DIAGRAM_ACTION_COMMAND,
  GO_TO_TABLE_TEXT,
  SHORTCUTS_FILTER,
  VIEW_ID,
} from './constants.js';
import type { DiagramEditorStore } from './diagramStore.js';
import type { DiagramPoster } from './treeViews.js';

/**
 * Mapa completo de `ActionId` → comando `dbmodeling.<acao>`.
 * `NEW_TABLE` já é registrado em `treeViews.ts` e fica fora do registro duplicado abaixo.
 */
export const ACTION_COMMAND_MAP: Readonly<Record<ActionId, string>> = {
  [ACTION_ID.SELECT_TOOL]: DIAGRAM_ACTION_COMMAND.SELECT_TOOL,
  [ACTION_ID.HAND_TOOL]: DIAGRAM_ACTION_COMMAND.HAND_TOOL,
  [ACTION_ID.NEW_TABLE]: DIAGRAM_ACTION_COMMAND.NEW_TABLE,
  [ACTION_ID.NEW_ENUM]: DIAGRAM_ACTION_COMMAND.NEW_ENUM,
  [ACTION_ID.GROUP_SELECTION]: DIAGRAM_ACTION_COMMAND.GROUP_SELECTION,
  [ACTION_ID.DELETE_SELECTION]: DIAGRAM_ACTION_COMMAND.DELETE_SELECTION,
  [ACTION_ID.RELAYOUT]: DIAGRAM_ACTION_COMMAND.RELAYOUT,
  [ACTION_ID.FOCUS_MODE]: DIAGRAM_ACTION_COMMAND.FOCUS_MODE,
  [ACTION_ID.TOGGLE_LINEAGE]: DIAGRAM_ACTION_COMMAND.TOGGLE_LINEAGE,
  [ACTION_ID.ZOOM_OUT]: DIAGRAM_ACTION_COMMAND.ZOOM_OUT,
  [ACTION_ID.ZOOM_IN]: DIAGRAM_ACTION_COMMAND.ZOOM_IN,
  [ACTION_ID.ZOOM_FIT]: DIAGRAM_ACTION_COMMAND.ZOOM_FIT,
  [ACTION_ID.ZOOM_TO_SELECTION]: DIAGRAM_ACTION_COMMAND.ZOOM_TO_SELECTION,
  [ACTION_ID.COPY]: DIAGRAM_ACTION_COMMAND.COPY,
  [ACTION_ID.CUT]: DIAGRAM_ACTION_COMMAND.CUT,
  [ACTION_ID.PASTE]: DIAGRAM_ACTION_COMMAND.PASTE,
  [ACTION_ID.DUPLICATE]: DIAGRAM_ACTION_COMMAND.DUPLICATE,
  [ACTION_ID.SELECT_ALL]: DIAGRAM_ACTION_COMMAND.SELECT_ALL,
  [ACTION_ID.RENAME_SELECTION]: DIAGRAM_ACTION_COMMAND.RENAME_SELECTION,
  [ACTION_ID.UNGROUP_SELECTION]: DIAGRAM_ACTION_COMMAND.UNGROUP_SELECTION,
  [ACTION_ID.ALIGN_LEFT]: DIAGRAM_ACTION_COMMAND.ALIGN_LEFT,
  [ACTION_ID.ALIGN_CENTER_X]: DIAGRAM_ACTION_COMMAND.ALIGN_CENTER_X,
  [ACTION_ID.ALIGN_RIGHT]: DIAGRAM_ACTION_COMMAND.ALIGN_RIGHT,
  [ACTION_ID.ALIGN_TOP]: DIAGRAM_ACTION_COMMAND.ALIGN_TOP,
  [ACTION_ID.ALIGN_CENTER_Y]: DIAGRAM_ACTION_COMMAND.ALIGN_CENTER_Y,
  [ACTION_ID.ALIGN_BOTTOM]: DIAGRAM_ACTION_COMMAND.ALIGN_BOTTOM,
  [ACTION_ID.DISTRIBUTE_X]: DIAGRAM_ACTION_COMMAND.DISTRIBUTE_X,
  [ACTION_ID.DISTRIBUTE_Y]: DIAGRAM_ACTION_COMMAND.DISTRIBUTE_Y,
  [ACTION_ID.TOGGLE_CARD_DETAIL]: DIAGRAM_ACTION_COMMAND.TOGGLE_CARD_DETAIL,
  [ACTION_ID.TOGGLE_ALL_CARD_DETAIL]: DIAGRAM_ACTION_COMMAND.TOGGLE_ALL_CARD_DETAIL,
  [ACTION_ID.TOGGLE_GROUP_COLLAPSE]: DIAGRAM_ACTION_COMMAND.TOGGLE_GROUP_COLLAPSE,
  [ACTION_ID.COLLAPSE_ALL_GROUPS]: DIAGRAM_ACTION_COMMAND.COLLAPSE_ALL_GROUPS,
  [ACTION_ID.EXPAND_ALL_GROUPS]: DIAGRAM_ACTION_COMMAND.EXPAND_ALL_GROUPS,
};

/** Comandos de ação registrados por este módulo (`NEW_TABLE` já vem de `registerTreeViews`). */
const OWNED_ACTION_ENTRIES: ReadonlyArray<readonly [ActionId, string]> = (
  Object.entries(ACTION_COMMAND_MAP) as Array<[ActionId, string]>
).filter(([actionId]) => actionId !== ACTION_ID.NEW_TABLE);

interface TablePickItem extends vscode.QuickPickItem {
  tableName: string;
}

/** QuickPick "Ir para tabela…": lista as tabelas do `outline` ativo e envia `reveal`. */
async function goToTable(store: DiagramEditorStore, poster: DiagramPoster): Promise<void> {
  const active = store.active;
  if (!active) {
    void vscode.window.showInformationMessage(GO_TO_TABLE_TEXT.NO_ACTIVE_DIAGRAM);
    return;
  }
  const tables = active.outline?.tables ?? [];
  if (tables.length === 0) {
    void vscode.window.showInformationMessage(GO_TO_TABLE_TEXT.NO_TABLES);
    return;
  }
  const items: TablePickItem[] = tables.map((table) => ({
    label: table.name,
    description: table.group,
    detail: GO_TO_TABLE_TEXT.columnsCount(table.columns.length),
    tableName: table.name,
  }));
  const picked = await vscode.window.showQuickPick(items, {
    placeHolder: GO_TO_TABLE_TEXT.PLACEHOLDER,
  });
  if (!picked) return;
  await poster.postToEditor(active.editorId, {
    type: DIAGRAM_EVENT.REVEAL,
    kind: ELEMENT_KIND.TABLE,
    name: picked.tableName,
  });
}

/**
 * Registra os comandos de ação do diagrama (`run_action`), o QuickPick "Ir para tabela…"
 * e o atalho "Atalhos de teclado" (ticket 08).
 */
export function registerDiagramCommands(
  context: vscode.ExtensionContext,
  store: DiagramEditorStore,
  poster: DiagramPoster
): void {
  const sendAction = async (actionId: ActionId): Promise<void> => {
    const active = store.active;
    if (!active) return;
    await poster.postToEditor(active.editorId, { type: DIAGRAM_EVENT.RUN_ACTION, id: actionId });
  };

  for (const [actionId, commandId] of OWNED_ACTION_ENTRIES) {
    context.subscriptions.push(vscode.commands.registerCommand(commandId, () => sendAction(actionId)));
  }

  context.subscriptions.push(
    vscode.commands.registerCommand(COMMAND_ID.GO_TO_TABLE, () => goToTable(store, poster)),
    vscode.commands.registerCommand(COMMAND_ID.SHOW_SHORTCUTS, () =>
      vscode.commands.executeCommand(BUILTIN_COMMAND.OPEN_KEYBINDINGS, SHORTCUTS_FILTER)
    ),
    vscode.commands.registerCommand(COMMAND_ID.OPEN_PROPERTIES, () =>
      vscode.commands.executeCommand(BUILTIN_COMMAND.focusView(VIEW_ID.PROPERTIES))
    )
  );
}
