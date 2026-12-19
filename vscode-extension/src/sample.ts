import * as vscode from 'vscode';
import { DBML_EXTENSION, GLOBAL_STATE_KEY, SAMPLE_MEDIA_PATH, UNTITLED_SCHEME } from './constants.js';

export type OpenInCanvasFn = (uri: vscode.Uri, column?: vscode.ViewColumn) => Promise<void>;

export interface FirstRunSampleDeps {
  findDbmlFiles: () => PromiseLike<vscode.Uri[]>;
  openInCanvas: OpenInCanvasFn;
  hasUserAction: () => boolean;
  hasActiveDiagram: () => boolean;
  hasOpenDbmlDocument?: () => boolean;
}

/** Lê o texto embutido de `media/sample.dbml`. */
export async function readSampleContent(extensionUri: vscode.Uri): Promise<string> {
  const bytes = await vscode.workspace.fs.readFile(vscode.Uri.joinPath(extensionUri, ...SAMPLE_MEDIA_PATH));
  return new TextDecoder().decode(bytes);
}

/**
 * Abre o `sample.dbml` num documento virtual `untitled:` (sem escrever nada no disco) e exibe no
 * canvas visual. Se um `untitled:` DBML com o mesmo conteúdo já estiver aberto, reutiliza-o.
 */
export async function openSampleDocument(
  context: Pick<vscode.ExtensionContext, 'extensionUri' | 'globalState'>,
  openInCanvas: OpenInCanvasFn
): Promise<vscode.Uri> {
  const sample = await readSampleContent(context.extensionUri);
  const existing = vscode.workspace.textDocuments?.find(
    (d) => d.uri.scheme === UNTITLED_SCHEME && d.languageId === 'dbml' && d.getText() === sample
  );
  const doc = existing ?? (await vscode.workspace.openTextDocument({ language: 'dbml', content: sample }));
  await context.globalState.update(GLOBAL_STATE_KEY.SAMPLE_SHOWN, true);
  await openInCanvas(doc.uri);
  return doc.uri;
}

/** `true` quando há algum editor/documento `.dbml` já aberto na janela do VS Code. */
function defaultHasOpenDbmlDocument(): boolean {
  const active = vscode.window.activeTextEditor?.document.uri;
  if (active && active.path.toLowerCase().endsWith(DBML_EXTENSION)) return true;
  return (vscode.workspace.textDocuments ?? []).some((d) => d.uri.path.toLowerCase().endsWith(DBML_EXTENSION));
}

/**
 * Avalia uma única vez (na 1ª ativação da extensão) se o `sample.dbml` deve abrir automaticamente.
 * Só abre quando não há nenhum `.dbml` aberto nem encontrado no workspace; em qualquer caso grava
 * `GLOBAL_STATE_KEY.SAMPLE_SHOWN = true` para nunca abrir sozinho nas próximas vezes.
 */
export async function maybeOpenFirstRunSample(
  context: Pick<vscode.ExtensionContext, 'extensionUri' | 'globalState'>,
  deps: FirstRunSampleDeps
): Promise<boolean> {
  if (context.globalState.get<boolean>(GLOBAL_STATE_KEY.SAMPLE_SHOWN, false)) {
    return false;
  }
  await context.globalState.update(GLOBAL_STATE_KEY.SAMPLE_SHOWN, true);
  if (deps.hasUserAction() || deps.hasActiveDiagram()) {
    return false;
  }
  const hasOpenDbml = deps.hasOpenDbmlDocument ?? defaultHasOpenDbmlDocument;
  if (hasOpenDbml()) {
    return false;
  }
  const files = await deps.findDbmlFiles();
  if (files.length > 0 || deps.hasUserAction() || deps.hasActiveDiagram() || hasOpenDbml()) {
    return false;
  }
  await openSampleDocument(context, deps.openInCanvas);
  return true;
}
