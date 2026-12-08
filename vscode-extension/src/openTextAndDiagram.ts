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

/** Aba de texto simples ativa do grupo ativo (não um diff, uma comparação de merge ou o próprio diagrama). */
function activePlainTextTab(): vscode.Tab | undefined {
  const tab = vscode.window.tabGroups.activeTabGroup.activeTab;
  return tab?.input instanceof vscode.TabInputText ? tab : undefined;
}

const isDiagramInputOf = (input: unknown, key: string): boolean =>
  input instanceof vscode.TabInputCustom && input.viewType === DIAGRAM_EDITOR_VIEW_TYPE && input.uri.toString() === key;

const isTextInputOf = (input: unknown, key: string): boolean => input instanceof vscode.TabInputText && input.uri.toString() === key;

/** Alguma aba (de qualquer grupo) já mostra o diagrama deste documento. */
const hasDiagramTab = (key: string): boolean =>
  vscode.window.tabGroups.all.some((group) => group.tabs.some((tab) => isDiagramInputOf(tab.input, key)));

/** Sobrou alguma aba (texto ou diagrama) deste documento? */
const hasAnyTab = (key: string): boolean =>
  vscode.window.tabGroups.all.some((group) =>
    group.tabs.some((tab) => isTextInputOf(tab.input, key) || isDiagramInputOf(tab.input, key))
  );

/** O diagrama do documento ainda é a aba ativa do grupo ativo (o usuário não mudou de aba nem de grupo)? */
const diagramIsActiveTab = (key: string): boolean =>
  isDiagramInputOf(vscode.window.tabGroups.activeTabGroup.activeTab?.input, key);

/**
 * Modo `dbmodeling.defaultEditor = "both"`: ao mostrar um `.dbml` como texto, abre também o diagrama
 * em outra aba do mesmo grupo (como nas telas do protótipo) e devolve o foco ao texto.
 *
 * - Uma vez por documento: fechar a aba do diagrama e voltar ao texto não a reabre. O controle só
 *   se reinicia quando não sobra nenhuma aba (texto nem diagrama) do documento (`onDidChangeTabs`);
 * - aba de texto em preview (clique simples no Explorer): não abre o diagrama, porque uma aba nova
 *   abriria no lugar do preview. Quando a aba é fixada (edição, duplo clique) o `onDidChangeTabs`
 *   reavalia e o diagrama abre;
 * - o foco só volta ao texto se o diagrama recém-aberto ainda é a aba ativa do grupo ativo; se o
 *   usuário já mudou de aba ou de grupo, não rouba o foco;
 * - não depende de `priority` do editor customizado, que continua `option`: a abertura padrão,
 *   o Source Control (diffs) e os conflitos de merge seguem em texto.
 */
export function registerOpenTextAndDiagram(context: vscode.ExtensionContext): void {
  const handled = new Set<string>();

  const consider = async (editor: vscode.TextEditor | undefined): Promise<void> => {
    if (!editor || readDefaultEditor() !== DEFAULT_EDITOR_MODE.BOTH) return;
    const { document, viewColumn } = editor;
    const textTab = activePlainTextTab();
    if (!isDbmlText(document.uri) || !textTab || textTab.isPreview) return;
    const key = document.uri.toString();
    if (handled.has(key)) return;
    handled.add(key);
    if (hasDiagramTab(key)) return;
    await vscode.commands.executeCommand(COMMAND_ID.OPEN_WITH, document.uri, DIAGRAM_EDITOR_VIEW_TYPE, {
      viewColumn,
      preserveFocus: true,
      preview: false,
    });
    if (!diagramIsActiveTab(key)) return;
    await vscode.window.showTextDocument(document, { viewColumn, preview: false });
  };

  const onTabsChange = (): void => {
    for (const key of [...handled]) if (!hasAnyTab(key)) handled.delete(key);
    void consider(vscode.window.activeTextEditor);
  };

  context.subscriptions.push(
    vscode.window.onDidChangeActiveTextEditor((editor) => void consider(editor)),
    vscode.window.tabGroups.onDidChangeTabs(onTabsChange)
  );
  void consider(vscode.window.activeTextEditor);
}
