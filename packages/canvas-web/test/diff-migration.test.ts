// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { databaseLabel } from '../src/connect-db';
import { CONNECT_DIALOG, DIFF_ACT, MIGRATION_DIRECTION, MIGRATION_WARNING } from '../src/constants';
import { setLanguage } from '../src/i18n';
import type { Column, DiffResult, IntrospectRequest, IntrospectResult, MigrationResult, WasmApi } from '../src/types';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount } from './helpers/harness';

const SOURCE = 'Table users { id int [pk]\n full_name varchar }';
const DATABASE = 'Table users { id int [pk]\n name varchar }\nTable legacy { id int }';
const HINT = 'users.name=users.full_name';
const SECRET = 's3nh@';
const col = (name: string, ty = 'int'): Column => ({ name, ty, pk: false, not_null: false, unique: false }) as Column;

const DRIFT: DiffResult = {
  summary: { added: 1, removed: 2, modified: 0 },
  diff: {
    tables: [
      {
        kind: 'modified',
        value: {
          name: 'users',
          props: null,
          columns: [
            { kind: 'added', value: col('full_name', 'varchar') },
            { kind: 'removed', value: col('name', 'varchar') },
          ],
          indexes: [],
        },
      },
      { kind: 'removed', value: { name: 'legacy', columns: [col('id')], indexes: [] } as never },
    ],
    enums: [],
    refs: [],
  },
};
const EMPTY: DiffResult = { summary: { added: 0, removed: 0, modified: 0 }, diff: { tables: [], enums: [], refs: [] } };

function setup(drift: () => DiffResult = () => DRIFT) {
  const introspect = vi.fn(async (_req: IntrospectRequest): Promise<IntrospectResult> => ({ dbml: DATABASE, warnings: [], tables: 2 }));
  const exportFile = vi.fn(async () => {});
  const requestGitBase = vi.fn(async () => ({ ok: true as const, source: DATABASE }));
  const transport = Object.assign(fakeTransport(), { introspect, exportFile, requestGitBase });
  const wasm = {
    ...fakeWasm(),
    diff_dbml: vi.fn(() => DRIFT),
    drift_report: vi.fn(drift),
    bring_to_model: vi.fn((model: string) => `${model}\n// do banco`),
    migration_sql: vi.fn(({ renames }: { renames: string[] }): MigrationResult => ({
      up: renames.length ? 'RENAME <up>;' : 'ALTER up;',
      down: 'ALTER down;',
      warnings: renames.length
        ? []
        : [
            { code: MIGRATION_WARNING.COLUMN_DROPPED, target: 'users.name', destructive: true },
            { code: MIGRATION_WARNING.POSSIBLE_RENAME, target: HINT, destructive: false },
          ],
      down_warnings: [],
    })),
  };
  const { root, workbench } = mount(transport, wasm as unknown as WasmApi);
  transport.update(SOURCE, undefined, { saved: true, documentId: '/ws/schema.dbml' });
  const wb = workbench as unknown as { runAction(id: string): void };
  const $ = <T extends HTMLElement>(sel: string) => root.querySelector(sel) as T;
  const act = async (name: string, extra = '') => {
    $(`[data-act="${name}"]${extra}`).click();
    await frame();
  };
  return { root, wb, $, act, wasm, introspect, transport, exportFile, requestGitBase };
}

async function compared(drift?: () => DiffResult) {
  const ctx = setup(drift);
  await frame();
  ctx.wb.runAction('CompareDatabase');
  for (const [id, value] of [['#db-host', 'db.local'], ['#db-database', 'loja'], ['#db-user', 'admin'], [`#${CONNECT_DIALOG.PASSWORD_ID}`, SECRET]]) {
    const input = ctx.$<HTMLInputElement>(id);
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  }
  ctx.$<HTMLButtonElement>('#db-connect').click();
  await frame();
  await frame();
  return ctx;
}

beforeEach(() => {
  installDomStubs();
  Element.prototype.scrollIntoView = () => {};
  document.body.innerHTML = '';
  localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
});
afterEach(() => {
  setLanguage('pt-BR');
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('comparar com o banco', () => {
  it('lê com os nomes das constraints, mostra as diferenças e nunca a credencial', async () => {
    const { $, root, introspect, wasm, transport } = await compared();
    expect(introspect.mock.calls[0][0]).toMatchObject({ constraint_names: true });
    expect(wasm.drift_report).toHaveBeenCalledWith(SOURCE, DATABASE, 'postgres', []);
    expect($('#sidebar').textContent).toContain('legacy');
    expect($('#sidebar').textContent).toContain('postgres://db.local');
    expect(root.innerHTML).not.toContain(SECRET);
    expect(root.querySelectorAll('.card.diff-ghost')).toHaveLength(1);
    expect(transport.patches).toHaveLength(0);
  });

  it('banco igual ao modelo mostra que está em dia', async () => {
    const { $ } = await compared(() => EMPTY);
    expect($('#sidebar').textContent).toContain('Banco em dia com o modelo.');
    expect($(`[data-act="${DIFF_ACT.BRING_ALL}"]`)).toBeNull();
  });

  it('tentar novamente refaz com o banco, não com o git', async () => {
    let fail = true;
    const { act, $, requestGitBase } = await compared(() => {
      if (fail) throw 'head has DBML errors: line 1';
      return DRIFT;
    });
    fail = false;
    await act(DIFF_ACT.RETRY);
    expect(requestGitBase).not.toHaveBeenCalled();
    expect($('#sidebar').textContent).toContain('legacy');
  });

  it('traz só o item escolhido, num patch que um undo desfaz', async () => {
    const { act, wasm, transport, wb } = await compared();
    await act(DIFF_ACT.BRING, '[data-diff-id="columns:removed:users.name"]');
    const [model, changes] = wasm.bring_to_model.mock.calls[0] as unknown as [string, DiffResult['diff']];
    expect(model).toBe(SOURCE);
    expect(changes).toMatchObject({ tables: [{ kind: 'modified', value: { name: 'users', columns: [{ kind: 'removed', value: { name: 'name' } }] } }], enums: [], refs: [] });
    expect((changes.tables[0].value as { columns: unknown[] }).columns).toHaveLength(1);
    expect(transport.patches).toHaveLength(1);
    wb.runAction('Undo');
    await frame();
    expect(transport.patches.at(-1)?.updated_source).toBe(SOURCE);
  });

  it('traz tudo com o diff inteiro', async () => {
    const { act, wasm } = await compared();
    await act(DIFF_ACT.BRING_ALL);
    expect(wasm.bring_to_model).toHaveBeenCalledWith(SOURCE, DRIFT.diff);
  });

  it('rótulo do banco não leva usuário nem senha', () => {
    const req = { dialect: 'mysql', host: 'h', port: 3306, database: 'd', user: 'u', password: SECRET, path: '', schemas: [] } as unknown as IntrospectRequest;
    expect(databaseLabel(req)).toBe('mysql://h:3306/d');
    expect(databaseLabel({ ...req, dialect: 'sqlite', path: '/a/b/loja.db' })).toBe('loja.db');
  });
});

describe('preview da migração', () => {
  it('a partir do git: escolhe o dialeto, o sentido e salva o script', async () => {
    const { wb, $, act, wasm, exportFile } = setup();
    await frame();
    wb.runAction('GenerateMigration');
    await frame();
    await frame();
    expect(wasm.migration_sql).toHaveBeenLastCalledWith(expect.objectContaining({ base: DATABASE, head: SOURCE, database: false, dialect: 'postgres' }));
    await act(DIFF_ACT.DIALECT, '[data-choice="mysql"]');
    expect(wasm.migration_sql).toHaveBeenLastCalledWith(expect.objectContaining({ dialect: 'mysql' }));
    await act(DIFF_ACT.DIRECTION, `[data-choice="${MIGRATION_DIRECTION.DOWN}"]`);
    expect($('.mig-sql').textContent).toBe('ALTER down;');
    await act(DIFF_ACT.SAVE_SQL);
    expect(exportFile).toHaveBeenCalledWith('migration.mysql.down.sql', 'ALTER down;', false);
    await act(DIFF_ACT.MIGRATION_CLOSE);
    expect($('.mig')).toBeNull();
    expect($('#sidebar').textContent).toContain('legacy');
  });

  it('"Foi renomeado" declara a dica e pode ser desfeito', async () => {
    const { act, $ } = await compared();
    await act(DIFF_ACT.MIGRATE);
    expect($(`[data-act="${DIFF_ACT.DIALECT}"]`)).toBeNull();
    expect($('.mig-warns').textContent).toContain('Remove a coluna users.name');
    await act(DIFF_ACT.RENAME);
    expect($('.mig-sql').textContent).toBe('RENAME <up>;');
    expect($('.mig-warns').textContent).toContain('Renomeado: users.name → users.full_name');
    await act(DIFF_ACT.RENAME);
    expect($('.mig-sql').textContent).toBe('ALTER up;');
  });

  it('texto inválido durante a digitação não descarta a renomeação declarada', async () => {
    let invalid = false;
    const { act, $, wasm, transport } = await compared(() => {
      if (invalid) throw 'head has DBML errors: line 1';
      return DRIFT;
    });
    const generate = wasm.migration_sql.getMockImplementation()!;
    wasm.migration_sql.mockImplementation((req) => {
      if (invalid) throw 'head has DBML errors: line 1';
      return generate(req);
    });
    await act(DIFF_ACT.MIGRATE);
    await act(DIFF_ACT.RENAME);
    invalid = true;
    transport.update(`${SOURCE}\nTable x {`, undefined, { saved: false, documentId: '/ws/schema.dbml' });
    await frame();
    expect($('.mig-sql')).toBeNull();
    invalid = false;
    transport.update(`${SOURCE}\nTable x { id int }`, undefined, { saved: false, documentId: '/ws/schema.dbml' });
    await frame();
    expect($('.mig-sql').textContent).toBe('RENAME <up>;');
  });
});
