// @vitest-environment jsdom
/** Interface da paridade DBML 2025–2026 (#193): propriedades, Records, linhagem, export e diff. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DBML_2026_UI } from '../src/constants';
import { buildDiffView, groupCounts } from '../src/diff/model';
import type { Command, DiffResult, SidecarLayout, WasmApi } from '../src/types';
import type { WorkbenchState } from '../src/workbench/state';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const SOURCE = 'Table users { id int }';
const prop = (key: string, value: string) => ({ [key]: { key, value, kind: 'string' } });

function wasm2026(): WasmApi {
  const base = fakeWasm();
  const analysis = base.parse_and_analyze(SOURCE);
  const [users] = analysis.schema.tables;
  Object.assign(users, { properties: prop('owner', 'ana'), record_count: 60 });
  Object.assign(users.columns[1], { properties: prop('pii', 'true') });
  analysis.schema.groups = [{ name: 'g', tables: ['users'], properties: prop('team', 'x') }] as never;
  return {
    ...base,
    parse_and_analyze: () => analysis,
    apply_command: vi.fn(base.apply_command),
    query_records: () => ({
      columns: ['id', 'email'],
      rows: [[{ raw: '1', kind: 'number' }, { raw: "a'b", kind: 'string' }]],
      literals: [['1', "'a\\'b'"]],
      total_rows: 60,
      offset: 0,
    }),
    export_sql_ddl: vi.fn(() => 'ddl'),
    export_sql_with_records: vi.fn(() => 'ddl+insert'),
  } as unknown as WasmApi;
}

async function setup(layout?: SidecarLayout) {
  const transport = fakeTransport();
  const saveLayout = vi.fn(async (_: SidecarLayout) => {});
  const exportFile = vi.fn(async () => {});
  Object.assign(transport, { saveLayout, exportFile });
  const wasm = wasm2026();
  const { root, workbench } = mount(transport, wasm);
  transport.update(SOURCE, layout);
  await frame();
  const parts = partsOf(workbench);
  const { s: state } = parts.inspector as unknown as { s: WorkbenchState };
  state.selection = ['users'];
  state.openCol = 'email';
  state.openColTable = 'users';
  parts.inspector.renderInspector();
  const commands = () => vi.mocked(wasm.apply_command).mock.calls.map(([, c]) => c as Command);
  const field = (selector: string) => root.querySelector(selector) as HTMLInputElement;
  const change = (input: HTMLInputElement, value: string) => {
    input.value = value;
    parts.inspector.onInspectorChange(input);
  };
  return { root, parts, wasm, saveLayout, exportFile, commands, field, change };
}

describe('DBML 2025–2026 no workbench', () => {
  beforeEach(() => {
    installDomStubs();
    document.body.innerHTML = '';
    localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  it('edita chave e valor de propriedades de tabela, coluna e grupo', async () => {
    const { commands, field, change } = await setup();
    const at = (edit: string, kind: string) => field(`[data-edit="${edit}"][data-kind="${kind}"]`);
    change(at(DBML_2026_UI.EDIT_PROP_VALUE, 'table'), 'bia');
    change(at(DBML_2026_UI.EDIT_PROP_KEY, 'column'), 'lgpd');
    change(at(DBML_2026_UI.EDIT_PROP_VALUE, 'group'), 'y');
    expect(commands()).toEqual([
      { action: 'set_custom_property', payload: { target_kind: 'table', target: 'users', column: undefined, key: 'owner', value: 'bia' } },
      { action: 'rename_custom_property', payload: { target_kind: 'column', target: 'users', column: 'email', old_key: 'pii', new_key: 'lgpd' } },
      { action: 'set_custom_property', payload: { target_kind: 'group', target: 'g', column: undefined, key: 'team', value: 'y' } },
    ]);
  });

  it('desfaz no campo a chave recusada pelo núcleo', async () => {
    const { wasm, field, change } = await setup();
    vi.mocked(wasm.apply_command).mockImplementation(() => {
      throw new Error('Cannot rename');
    });
    const key = field(`[data-edit="${DBML_2026_UI.EDIT_PROP_KEY}"][data-kind="table"]`);
    change(key, 'note');
    expect(key.value).toBe('owner');
  });

  it('adiciona e exclui propriedade pelos botões', async () => {
    const { root, commands } = await setup();
    const click = (act: string) =>
      (root.querySelector(`[data-act="${act}"][data-kind="table"]`) as HTMLElement).click();
    click(DBML_2026_UI.ACT_ADD_PROP);
    click(DBML_2026_UI.ACT_DEL_PROP);
    expect(commands().map((c) => c.action)).toEqual(['add_custom_property', 'set_custom_property']);
  });

  it('mostra o literal exato da célula e envia o texto digitado', async () => {
    const { root, commands, field, change } = await setup();
    const cell = field(`[data-edit="${DBML_2026_UI.EDIT_RECORD_CELL}"][data-cell="1"]`);
    expect(cell.value).toBe("'a\\'b'");
    change(cell, "O'Brien");
    expect(commands()).toEqual([
      { action: 'update_record_cell', payload: { table: 'users', row_index: 0, column_index: 1, input: "O'Brien" } },
    ]);
    expect(root.querySelector(`[data-act="${DBML_2026_UI.ACT_OPEN_EDITOR_RECORDS}"]`)).not.toBeNull();
  });

  it('grava a visibilidade da linhagem no sidecar e preserva as outras chaves', async () => {
    const { parts, saveLayout } = await setup({ tables: {}, colors: { users: '#fff' } });
    parts.actions.runAction('ToggleLineage');
    await parts.doc.saveLayout();
    expect(saveLayout.mock.lastCall![0]).toMatchObject({ show_lineage: false, colors: { users: '#fff' } });
    parts.actions.runAction('ToggleLineage');
    await parts.doc.saveLayout();
    expect(saveLayout.mock.lastCall![0]).not.toHaveProperty('show_lineage');
  });

  it('exporta SQL com dados só quando a opção está ligada', async () => {
    const { parts, exportFile } = await setup();
    parts.actions.runAction('ExportSqlPostgres');
    await frame();
    parts.actions.runAction('ToggleSqlRecords');
    parts.actions.runAction('ExportSqlPostgres');
    await frame();
    expect(exportFile.mock.calls.map((c: unknown[]) => c[1])).toEqual(['ddl', 'ddl+insert']);
  });

  it('lista dados alterados num grupo próprio do diff', () => {
    const result: DiffResult = {
      diff: { tables: [], enums: [], refs: [], records: [{ schema: 'app', name: 'users', before_rows: 1, after_rows: 2 }] },
      summary: { added: 0, removed: 0, modified: 0 },
    };
    const view = buildDiffView(result);
    expect(groupCounts(view).data).toBe(1);
    expect(view.items[0]).toMatchObject({ label: 'app.users', detail: '1 → 2' });
    expect(view.tables.size).toBe(0);
  });
});
