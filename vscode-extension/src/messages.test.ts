import { describe, expect, it } from 'vitest';
import { DIAGRAM_COMMAND } from '../shared/protocol.js';
import { parseDiagramMessage } from './messages.js';

const pos = (line: number, character: number) => ({ line, character });
const range = { start: pos(0, 0), end: pos(0, 3) };

function ok(raw: unknown) {
  const r = parseDiagramMessage(raw);
  if (!r.ok) throw new Error(`esperava válida: ${r.reason}`);
  return r.message;
}

function bad(raw: unknown) {
  const r = parseDiagramMessage(raw);
  expect(r.ok).toBe(false);
  return r as Extract<typeof r, { ok: false }>;
}

describe('parseDiagramMessage', () => {
  it('rejeita o que não é objeto ou não tem command conhecido', () => {
    for (const raw of [null, undefined, 'x', 42, [], {}, { command: 5 }, { command: 'rm_rf' }]) bad(raw);
  });

  it('rejeita comandos legados do workbench antigo (ticket 12)', () => {
    for (const command of [
      'save_session',
      'save_guide_state',
      'check_cli',
      'git_base',
      'acp_command',
      'open_file',
      'new_file',
      'save_document',
      'test_connection',
      'introspect',
    ]) {
      expect(bad({ command, id: 1 }).reason).toContain('unknown command');
    }
  });

  it('rejeita id que não é número finito', () => {
    bad({ command: DIAGRAM_COMMAND.READY, id: 'x' });
    bad({ command: DIAGRAM_COMMAND.READY, id: NaN });
  });

  it('comandos sem payload passam (ready e import_sql)', () => {
    for (const command of [DIAGRAM_COMMAND.READY, DIAGRAM_COMMAND.IMPORT_SQL]) {
      expect(ok({ command, id: 1 }).command).toBe(command);
    }
  });

  describe('área de transferência', () => {
    it('clipboard_write exige texto e preserva o id', () => {
      expect(ok({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id: -1, text: 'Table a {}' })).toEqual({
        command: DIAGRAM_COMMAND.CLIPBOARD_WRITE,
        id: -1,
        text: 'Table a {}',
      });
      bad({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id: -1 });
      bad({ command: DIAGRAM_COMMAND.CLIPBOARD_WRITE, id: -1, text: 5 });
    });

    it('clipboard_read não tem corpo', () => {
      expect(ok({ command: DIAGRAM_COMMAND.CLIPBOARD_READ, id: -2 })).toMatchObject({ command: DIAGRAM_COMMAND.CLIPBOARD_READ, id: -2 });
    });
  });

  describe('apply_patch', () => {
    const patch = { range, new_text: 'x', expected_source: 'abc' };
    it('aceita patch válido', () => {
      expect(ok({ command: 'apply_patch', id: 1, base_version: 4, patch })).toMatchObject({
        command: 'apply_patch',
        base_version: 4,
        patch,
      });
    });
    it('exige base_version inteiro não negativo', () => {
      for (const base_version of [undefined, -1, 1.5, '3', null]) {
        expect(bad({ command: 'apply_patch', id: 1, base_version, patch }).reason).toMatch(/base_version/);
      }
    });
    it('rejeita patch malformado e preserva o id para resposta de erro', () => {
      const r = bad({ command: 'apply_patch', id: 3, base_version: 1, patch: { ...patch, new_text: 5 } });
      expect(r.id).toBe(3);
      bad({ command: 'apply_patch', base_version: 1, patch: null });
      bad({ command: 'apply_patch', base_version: 1, patch: { ...patch, expected_source: undefined } });
      bad({ command: 'apply_patch', base_version: 1, patch: { ...patch, range: { start: pos(-1, 0), end: pos(0, 0) } } });
      bad({ command: 'apply_patch', base_version: 1, patch: { ...patch, range: { start: pos(0, 1.5), end: pos(0, 2) } } });
      bad({ command: 'apply_patch', base_version: 1, patch: { ...patch, range: { start: pos(0, 0) } } });
    });
  });

  describe('save_layout', () => {
    it('exige layout objeto', () => {
      ok({ command: 'save_layout', layout: { a: 1 } });
      bad({ command: 'save_layout', layout: null });
      bad({ command: 'save_layout', layout: [] });
      bad({ command: 'save_layout', layout: 'x' });
    });
  });

  describe('diagnostics', () => {
    const d = { severity: 'error', message: 'm', range };
    it('aceita lista válida (inclusive vazia)', () => {
      ok({ command: 'diagnostics', diagnostics: [d, { ...d, severity: 'warning' }] });
      ok({ command: 'diagnostics', diagnostics: [] });
    });
    it('rejeita lista malformada', () => {
      bad({ command: 'diagnostics' });
      bad({ command: 'diagnostics', diagnostics: 'x' });
      bad({ command: 'diagnostics', diagnostics: [{ ...d, message: 1 }] });
      bad({ command: 'diagnostics', diagnostics: [{ ...d, range: {} }] });
      bad({ command: 'diagnostics', diagnostics: [null] });
    });
    it('limita a quantidade', () => {
      bad({ command: 'diagnostics', diagnostics: Array.from({ length: 10_001 }, () => d) });
    });
  });

  describe('export_file', () => {
    it('aceita texto e binário', () => {
      ok({ command: 'export_file', id: 1, filename: 'a.svg', content: '<svg/>', isBinary: false });
      ok({ command: 'export_file', filename: 'a.png', content: 'AAAA', isBinary: true });
    });
    it('rejeita nome com separador de caminho, vazio ou longo demais', () => {
      for (const filename of ['../x.svg', 'a/b.svg', 'a\\b.svg', '', 'x'.repeat(300), 5]) {
        bad({ command: 'export_file', filename, content: '', isBinary: false });
      }
    });
    it('rejeita content/isBinary com tipo errado', () => {
      bad({ command: 'export_file', filename: 'a', content: 1, isBinary: false });
      bad({ command: 'export_file', filename: 'a', content: '', isBinary: 'sim' });
    });
  });
});
