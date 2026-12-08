import * as vscode from 'vscode';
import { WORKBENCH_TEXT } from './constants.js';

/** Caminho legível para tooltip/lista; evita `fsPath` em esquemas virtuais (vscode-vfs etc.). */
export function displayPath(uri: vscode.Uri): string {
  return uri.scheme === 'file' ? uri.fsPath : uri.toString(true);
}

/** Ordenação estável por caminho, sem depender de `fsPath`. */
export function byPath(a: vscode.Uri, b: vscode.Uri): number {
  return a.path.localeCompare(b.path);
}

/** Teto de resultados para não varrer monorepos gigantes inteiros. */
export const MAX_DBML_FILES = 1000;

/**
 * Lista os `.dbml` do workspace respeitando `files.exclude` do usuário
 * (`exclude` indefinido = exclusões padrão do VS Code; um glob fixo as substituiria).
 */
export function findDbmlFiles(max: number = MAX_DBML_FILES): Thenable<vscode.Uri[]> {
  return vscode.workspace.findFiles('**/*.dbml', undefined, max);
}

/**
 * Escolha de um esquema do workspace (a antiga view Files virou esta ação): um só arquivo abre
 * direto; vários abrem um QuickPick ordenado por caminho. `undefined` se não há arquivo ou o usuário cancela.
 */
export async function pickDbmlFile(files: readonly vscode.Uri[]): Promise<vscode.Uri | undefined> {
  if (files.length <= 1) return files[0];
  const items = [...files].sort(byPath).map((uri) => ({
    label: uri.path.slice(uri.path.lastIndexOf('/') + 1),
    description: vscode.workspace.asRelativePath(uri),
    uri,
  }));
  const picked = await vscode.window.showQuickPick(items, { placeHolder: WORKBENCH_TEXT.PICK_FILE_PLACEHOLDER });
  return picked?.uri;
}
