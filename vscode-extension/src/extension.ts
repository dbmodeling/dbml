import type * as vscode from 'vscode';
import { activateExtension } from './activation.js';
import { nodeAgentLauncher } from './agentLauncher.node.js';
import { nodeCliHost } from './cliHost.node.js';

/** Entrada do extension host Node (desktop/remoto): inclui a execução da CLI dbml e dos agentes ACP. */
export function activate(context: vscode.ExtensionContext): void {
  activateExtension(context, nodeCliHost, nodeAgentLauncher);
}

export function deactivate(): void {}
