import type * as vscode from 'vscode';
import { activateExtension } from './activation.js';
import { nodeAcpHost } from './acpHost.node.js';
import { nodeCliHost } from './cliHost.node.js';

/** Entrada do extension host Node (desktop/remoto): inclui a execução da CLI dbml e agentes ACP. */
export function activate(context: vscode.ExtensionContext): void {
  activateExtension(context, nodeCliHost, nodeAcpHost);
}

export function deactivate(): void {}
