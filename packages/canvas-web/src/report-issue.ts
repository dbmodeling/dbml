/**
 * Link da ação "Reportar problema": abre o formulário de nova issue com versão, sistema e modalidade
 * preenchidos. Só esses valores entram no link (nada do schema, de arquivos abertos ou de caminhos).
 */

import { REPORT_ISSUE } from './constants';
import type { PlatformNavigatorLike } from './platform';

export interface ReportIssueInfo {
  version: string;
  system: string;
}

/** Plataforma do navegador (`userAgentData.platform` ou `navigator.platform`), nunca o user agent inteiro. */
export function describeSystem(
  nav: PlatformNavigatorLike | undefined = typeof navigator !== 'undefined' ? navigator : undefined
): string {
  return nav?.userAgentData?.platform || nav?.platform || REPORT_ISSUE.UNKNOWN_SYSTEM;
}

export function buildReportIssueUrl({ version, system }: ReportIssueInfo): string {
  const params: Array<[string, string]> = [
    [REPORT_ISSUE.KEY.VERSION, version],
    [REPORT_ISSUE.KEY.SYSTEM, system],
    [REPORT_ISSUE.KEY.MODALITY, REPORT_ISSUE.MODALITY],
  ];
  return `${REPORT_ISSUE.BASE_URL}&${params.map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&')}`;
}

/** Abre o formulário em nova aba, sem `opener`. */
export function openReportIssue(version: string): void {
  window.open(buildReportIssueUrl({ version, system: describeSystem() }), REPORT_ISSUE.WINDOW_TARGET, REPORT_ISSUE.WINDOW_FEATURES);
}
