/**
 * Leitura e escrita de arquivos do agente pelos buffers do VS Code (20.4): o documento aberto é
 * lido do buffer e gravado por `WorkspaceEdit`, então a mudança aparece no editor e no diagrama e o
 * desfazer do VS Code a reverte. Arquivo fechado devolve `null`/`false`: o `acp-bridge` usa o disco
 * (já validado pelo guarda de workspace do `acp-client`).
 */
import * as vscode from 'vscode';
import type { BridgeFiles } from './acpBridge.js';
import { AGENT_TEXT } from './constants.js';

function findOpenDocument(path: string): vscode.TextDocument | undefined {
  const target = vscode.Uri.file(path).toString();
  return vscode.workspace.textDocuments.find((doc) => doc.uri.toString() === target);
}

export function createBridgeFiles(): BridgeFiles {
  return {
    read: async (path) => findOpenDocument(path)?.getText() ?? null,
    write: async (path, content) => {
      const doc = findOpenDocument(path);
      if (!doc) return false;
      const whole = new vscode.Range(new vscode.Position(0, 0), doc.lineAt(doc.lineCount - 1).range.end);
      const edit = new vscode.WorkspaceEdit();
      edit.replace(doc.uri, whole, content);
      if (!(await vscode.workspace.applyEdit(edit))) throw new Error(AGENT_TEXT.WRITE_REFUSED);
      return true;
    },
  };
}
