import * as vscode from 'vscode';
import { DIAGRAM_COMMAND, DIAGRAM_EVENT, type DiagramToHost } from '../shared/protocol.js';
import { ACKNOWLEDGED_COMMANDS, DEFAULT_DOCUMENT_TITLE, NATIVE_FLOW_COMMAND, PATCH_TEXT } from './constants.js';

type ApplyPatchMessage = Extract<DiagramToHost, { command: typeof DIAGRAM_COMMAND.APPLY_PATCH }>;

/** O que cada roteador do host (diagrama e view Properties) fornece aos comandos que tratam igual. */
export interface SharedCommandContext {
  /** Documento alvo; a view Properties só o resolve (documento do diagrama ativo) quando o comando precisa dele. */
  getDocument(): vscode.TextDocument | Promise<vscode.TextDocument>;
  /** Reenvia o estado atual do documento ao webview (patch calculado sobre texto que já mudou). */
  resync(): void | Promise<void>;
  /** Avisa o usuário; quem chama decide a deduplicação (o diagrama avisa uma vez por tipo e arquivo). */
  warn(text: string): void;
}

/** Nome curto do documento para mensagens ao usuário. */
export function documentTitle(uri: vscode.Uri): string {
  return uri.path.split('/').pop() || DEFAULT_DOCUMENT_TITLE;
}

/**
 * Aplica o patch do webview como `WorkspaceEdit` (histórico nativo: Ctrl+Z / Ctrl+Y). Patch sobre versão ou
 * texto que já mudou é rejeitado sem tocar no documento e o webview recebe o estado atual; edição recusada
 * pelo VS Code (ex.: arquivo somente leitura) avisa o usuário.
 */
export async function applyDiagramPatch(message: ApplyPatchMessage, ctx: SharedCommandContext): Promise<void> {
  const document = await ctx.getDocument();
  const { patch } = message;
  if (message.base_version !== document.version) {
    await ctx.resync();
    throw new Error(PATCH_TEXT.STALE_VERSION(message.base_version, document.version));
  }
  if (patch.expected_source !== document.getText()) {
    await ctx.resync();
    throw new Error(PATCH_TEXT.CHANGED_OUTSIDE);
  }
  const range = new vscode.Range(
    new vscode.Position(patch.range.start.line, patch.range.start.character),
    new vscode.Position(patch.range.end.line, patch.range.end.character)
  );
  const edit = new vscode.WorkspaceEdit();
  edit.replace(document.uri, range, patch.new_text);
  if (!(await vscode.workspace.applyEdit(edit))) {
    ctx.warn(PATCH_TEXT.EDIT_REJECTED_WARNING(documentTitle(document.uri)));
    throw new Error(PATCH_TEXT.EDIT_REJECTED);
  }
}

type SharedHandler = (message: DiagramToHost, ctx: SharedCommandContext) => Promise<unknown>;

/**
 * Comandos que o diagrama e a view Properties tratam do mesmo jeito: um comando novo igual nos dois entra aqui,
 * sem mexer nos roteadores. O que é específico de cada um (ex.: `ready`, `new_table`) fica no `switch` dele.
 */
const SHARED_HANDLERS: Partial<Record<DiagramToHost['command'], SharedHandler>> = {
  [DIAGRAM_COMMAND.APPLY_PATCH]: (message, ctx) => applyDiagramPatch(message as ApplyPatchMessage, ctx),
  [DIAGRAM_COMMAND.IMPORT_SQL]: () => Promise.resolve(vscode.commands.executeCommand(NATIVE_FLOW_COMMAND.IMPORT_SQL)),
};

/** Executa o comando se ele é compartilhado; devolve `false` quando o roteador deve tratá-lo. Erros propagam. */
export async function runSharedCommand(message: DiagramToHost, ctx: SharedCommandContext): Promise<boolean> {
  const handler = SHARED_HANDLERS[message.command];
  if (!handler) return false;
  await handler(message, ctx);
  return true;
}

/** Confirmação (`result`) de um comando com `id`; `apply_patch` leva a versão nova do documento. */
export function ackFor(message: DiagramToHost, version: number) {
  if (message.id == null || !ACKNOWLEDGED_COMMANDS.includes(message.command)) return undefined;
  return message.command === DIAGRAM_COMMAND.APPLY_PATCH
    ? { type: DIAGRAM_EVENT.RESULT, id: message.id, version }
    : { type: DIAGRAM_EVENT.RESULT, id: message.id };
}
