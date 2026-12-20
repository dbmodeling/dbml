// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { catalog } from '../src/actions';
import { APP_VERSION } from '../src/guide';
import { buildReportIssueUrl, describeSystem } from '../src/report-issue';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount } from './helpers/harness';

const EXPECTED_KEYS = ['template', 'versao', 'sistema', 'modalidade'];

beforeEach(() => installDomStubs());
afterEach(() => vi.restoreAllMocks());

describe('Reportar problema', () => {
  it('monta o link do contrato com valores codificados', () => {
    expect(buildReportIssueUrl({ version: '1.0.0', system: 'Windows' })).toBe(
      'https://github.com/dbmodeling/dbml/issues/new?template=relatar-problema.yml' +
        '&versao=1.0.0&sistema=Windows&modalidade=Web'
    );
    const url = new URL(buildReportIssueUrl({ version: '1&x=2', system: 'Linux x86_64' }));
    expect([...url.searchParams.keys()]).toEqual(EXPECTED_KEYS);
    expect(url.searchParams.get('versao')).toBe('1&x=2');
    expect(url.searchParams.get('sistema')).toBe('Linux x86_64');
  });

  it('o sistema vem da plataforma, não do user agent inteiro', () => {
    expect(describeSystem({ userAgentData: { platform: 'macOS' }, platform: 'MacIntel', userAgent: 'Mozilla/5.0 muito longo' })).toBe('macOS');
    expect(describeSystem({ platform: 'Win32', userAgent: 'Mozilla/5.0' })).toBe('Win32');
    expect(describeSystem({})).toBe('unknown');
  });

  it('está na paleta, sem atalho, e a ação abre o link em nova aba sem opener e sem nome de arquivo', async () => {
    const entry = catalog().find((e) => e.id === 'ReportIssue');
    expect(entry).toMatchObject({ group: 'Ajuda', label: 'Reportar problema' });
    expect(entry?.key).toBe('');

    const open = vi.spyOn(window, 'open').mockReturnValue(null);
    const transport = fakeTransport();
    const { workbench } = mount(transport, fakeWasm());
    transport.update('Table clientes_secretos {\n  id int\n}\n', undefined, { title: 'segredo.dbml', documentId: '/proj/segredo.dbml', files: [] });
    await frame();
    workbench.runAction('ReportIssue');
    expect(open).toHaveBeenCalledTimes(1);
    const [url, target, features] = open.mock.calls[0];
    expect(target).toBe('_blank');
    expect(features).toBe('noopener');
    const parsed = new URL(String(url));
    expect([...parsed.searchParams.keys()]).toEqual(EXPECTED_KEYS);
    expect(parsed.searchParams.get('versao')).toBe(APP_VERSION);
    expect(parsed.searchParams.get('modalidade')).toBe('Web');
    expect(String(url)).not.toMatch(/segredo|clientes_secretos|\.dbml/);
  });
});
