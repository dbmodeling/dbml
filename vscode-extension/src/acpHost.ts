/**
 * Platform-independent ACP (Agent Client Protocol) host contract and path guardrail
 * helpers for the VS Code extension (implemented in `acpHost.node.ts` and `acpHost.web.ts`).
 */

import { ACP_LAYOUT_SIDECAR_SUFFIX } from './constants.js';

export interface AcpHostCallbacks {
  emitEvent(event: Record<string, unknown>): void;
  readActiveDocument(fsPath: string): Promise<string | undefined>;
  writeActiveDocument(fsPath: string, content: string): Promise<boolean>;
}

export interface AcpSessionBridge {
  handleCommand(command: Record<string, unknown>): Promise<void>;
  dispose(): void;
}

export interface AcpHost {
  createSession(workspaceRoot: string, callbacks: AcpHostCallbacks): AcpSessionBridge;
}

/**
 * Checks whether a filename or path targets a protected `.layout.json` sidecar file.
 */
export function isProtectedSidecarPath(targetPath: string): boolean {
  return targetPath.trim().toLowerCase().endsWith(ACP_LAYOUT_SIDECAR_SUFFIX);
}

/**
 * Formats an optional schema context object into a concise prompt prefix.
 */
export function formatSchemaContextPrefix(context: unknown): string {
  if (!context || typeof context !== 'object') return '';
  const ctx = context as {
    dbmlPath?: unknown;
    selectedTable?: unknown;
    selectedGroup?: unknown;
    diagnostics?: unknown;
  };
  const lines: string[] = [];
  if (typeof ctx.dbmlPath === 'string' && ctx.dbmlPath) {
    lines.push(`Active DBML file: ${ctx.dbmlPath}`);
  }
  if (typeof ctx.selectedTable === 'string' && ctx.selectedTable) {
    lines.push(`Selected table: ${ctx.selectedTable}`);
  }
  if (typeof ctx.selectedGroup === 'string' && ctx.selectedGroup) {
    lines.push(`Selected group: ${ctx.selectedGroup}`);
  }
  if (Array.isArray(ctx.diagnostics) && ctx.diagnostics.length > 0) {
    lines.push('Active diagnostics:');
    for (const d of ctx.diagnostics) {
      if (d && typeof d === 'object') {
        const diag = d as { severity?: unknown; message?: unknown; line?: unknown };
        const sev = typeof diag.severity === 'string' ? diag.severity : 'info';
        const msg = typeof diag.message === 'string' ? diag.message : '';
        const linePart = typeof diag.line === 'number' ? ` line ${diag.line}` : '';
        lines.push(`- [${sev}]${linePart}: ${msg}`);
      }
    }
  }
  return lines.length > 0 ? `[DB Modeling Context]\n${lines.join('\n')}\n\n` : '';
}
