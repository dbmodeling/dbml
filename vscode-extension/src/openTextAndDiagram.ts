import * as vscode from 'vscode';
import {
  COMMAND_ID,
  DBML_EXTENSION,
  DEFAULT_EDITOR_MODE,
  DIAGRAM_EDITOR_VIEW_TYPE,
  OPEN_BOTH_URI_SCHEMES,
} from './constants.js';
import { readDefaultEditor } from './editorAssociation.js';

const isDbmlText = (uri: vscode.Uri): boolean =>
  OPEN_BOTH_URI_SCHEMES.includes(uri.scheme) && uri.path.toLowerCase().endsWith(DBML_EXTENSION);

/** A aba ativa é um texto simples (não um diff, uma comparação de merge ou o próprio diagrama). */
const activeTabIsPlainText = (): boolean => vscode.window.tabGroups.activeTabGroup.activeTab?.input instanceof vscode.TabInputText;

/** Alguma aba (de qualquer grupo) já mostra o diagrama deste documento. */
function hasDiagramTab(uri: vscode.Uri): boolean {
  const key = uri.toString();
  return vscode.window.tabGroups.all.some((group) =>
    group.tabs.some(
      (tab) => tab.input instanceof vscode.TabInputCustom && tab.input.viewType === DIAGRAM_EDITOR_VIEW_TYPE && tab.input.uri.toString() === key
    )
  );
}

/**
 * Modo `dbmodeling.defaultEditor = "both"`: ao mostrar um `.dbml` como texto, abre também o diagrama
 * em outra aba do mesmo grupo (como nas telas do protótipo) e devolve o foco ao texto.
 *
 * - Uma vez por documento: fechar a aba do diagrama e voltar ao texto não a reabre (o controle só
 *   se reinicia quando o documento fecha);
 * - não depende de `priority` do editor customizado, que continua `option`: a abertura padrão,
 *   o Source Control (diffs) e os conflitos de merge seguem em texto.
 */
export function registerOpenTextAndDiagram(context: vscode.ExtensionContext): void {
  const handled = new Set<string>();

  const consider = async (editor: vscode.TextEditor | undefined): Promise<void> => {
    if (!editor || readDefaultEditor() !== DEFAULT_EDITOR_MODE.BOTH) return;
    const { document, viewColumn } = editor;
    if (!isDbmlText(document.uri) || !activeTabIsPlainText()) return;
    const key = document.uri.toString();
    if (handled.has(key)) return;
    handled.add(key);
    if (hasDiagramTab(document.uri)) return;
    await vscode.commands.executeCommand(COMMAND_ID.OPEN_WITH, document.uri, DIAGRAM_EDITOR_VIEW_TYPE, {
      viewColumn,
      preserveFocus: true,
      preview: false,
    });
    await vscode.window.showTextDocument(document, { viewColumn, preview: false });
  };

  context.subscriptions.push(
    vscode.window.onDidChangeActiveTextEditor((editor) => void consider(editor)),
    vscode.workspace.onDidCloseTextDocument((document) => handled.delete(document.uri.toString()))
  );
  void consider(vscode.window.activeTextEditor);
}
