import { beforeEach, describe, expect, it } from 'vitest';
import * as vscode from 'vscode';
import { REPORT_ISSUE } from './constants.js';
import { buildReportIssueUrl, describeHostSystem, registerReportIssue } from './reportIssue.js';
import { mockState, resetMock } from './test/vscode-mock.js';

const EXPECTED_KEYS = ['template', 'versao', 'sistema', 'modalidade'];

describe('Reportar problema', () => {
  beforeEach(() => resetMock());

  it('monta o link do contrato com valores codificados', () => {
    expect(buildReportIssueUrl({ version: '1.0.0', system: 'linux x64; VS Code 1.95.0' })).toBe(
      'https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml' +
        '&versao=1.0.0&sistema=linux%20x64%3B%20VS%20Code%201.95.0&modalidade=VS%20Code'
    );
  });

  it('o link tem só as 4 chaves e valores hostis são escapados', () => {
    const url = new URL(buildReportIssueUrl({ version: '1&x=2', system: 'a#b' }));
    expect([...url.searchParams.keys()]).toEqual(EXPECTED_KEYS);
    expect(url.searchParams.get('versao')).toBe('1&x=2');
    expect(url.searchParams.get('modalidade')).toBe(REPORT_ISSUE.MODALITY);
  });

  it('o comando abre o link no navegador sem nome de arquivo nem conteúdo do schema', async () => {
    const subscriptions: Array<{ dispose(): void }> = [];
    registerReportIssue({ subscriptions, extension: { packageJSON: { version: '0.9.5' } } } as unknown as vscode.ExtensionContext);
    mockState.textDocuments.set('file:///proj/segredo.dbml', {
      uri: vscode.Uri.file('/proj/segredo.dbml'),
      getText: () => 'Table clientes_secretos {}',
      lineCount: 1,
      lineAt: () => ({ range: { end: new vscode.Position(0, 0) } }),
    });
    await mockState.commandHandlers.get('dbmodeling.reportIssue')!();
    expect(mockState.externalUrls).toHaveLength(1);
    const url = new URL(mockState.externalUrls[0]);
    expect([...url.searchParams.keys()]).toEqual(EXPECTED_KEYS);
    expect(url.searchParams.get('versao')).toBe('0.9.5');
    expect(url.searchParams.get('sistema')).toBe(describeHostSystem(vscode.version));
    expect(mockState.externalUrls[0]).not.toMatch(/segredo|clientes_secretos|\.dbml/);
  });
});
