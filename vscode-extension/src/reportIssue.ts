import * as vscode from 'vscode';
import { COMMAND_ID, REPORT_ISSUE } from './constants.js';

export interface ReportIssueInfo {
  /** Versão da extensão (a mesma que o Marketplace mostra). */
  version: string;
  /** Sistema do host da extensão, p. ex. `win32 x64; VS Code 1.95.0`. */
  system: string;
}

/**
 * Link do formulário de nova issue. Só versão, sistema e modalidade entram no link: nada do `.dbml`,
 * do sidecar nem nomes ou caminhos de arquivo (a extensão não tem telemetria).
 */
export function buildReportIssueUrl({ version, system }: ReportIssueInfo): string {
  const params = [
    [REPORT_ISSUE.KEY.VERSION, version],
    [REPORT_ISSUE.KEY.SYSTEM, system],
    [REPORT_ISSUE.KEY.MODALITY, REPORT_ISSUE.MODALITY],
  ];
  return `${REPORT_ISSUE.BASE_URL}&${params.map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&')}`;
}

/** Sistema do host: `process` não existe no host web da extensão, onde vale só o rótulo de web. */
export function describeHostSystem(vscodeVersion: string): string {
  const base =
    typeof process !== 'undefined' && process.platform ? `${process.platform} ${process.arch}` : REPORT_ISSUE.WEB_HOST;
  return `${base}; ${REPORT_ISSUE.VSCODE_LABEL} ${vscodeVersion}`;
}

export function registerReportIssue(context: vscode.ExtensionContext): void {
  context.subscriptions.push(
    vscode.commands.registerCommand(COMMAND_ID.REPORT_ISSUE, () => {
      const url = buildReportIssueUrl({
        version: String(context.extension.packageJSON.version),
        system: describeHostSystem(vscode.version),
      });
      return vscode.env.openExternal(vscode.Uri.parse(url, true));
    })
  );
}
