// @vitest-environment jsdom
/** #239: ligar FK no inspetor nunca chuta a primeira tabela; pergunta o destino quando o nome não diz. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FK_PICK } from '../src/constants';
import type { Command, FkTargetResult, WasmApi } from '../src/types';
import type { WorkbenchState } from '../src/workbench/state';
import { fakeTransport, fakeWasm, frame, installDomStubs, mount, partsOf } from './helpers/harness';

const SOURCE = 'Table products { id int }\nTable users { id int }\nTable orders { id int\n buyer_id int\n user_id int }';
const column = (name: string, pk = false) => ({ name, ty: 'int', pk, not_null: pk, unique: false });

function shopWasm(target: FkTargetResult): WasmApi {
  const base = fakeWasm();
  const pos = { products: { x: 0, y: 0 }, users: { x: 300, y: 0 }, orders: { x: 600, y: 0 } };
  return {
    ...base,
    parse_and_analyze: () => ({
      schema: {
        tables: [
          { name: 'products', columns: [column('id', true)] },
          { name: 'users', columns: [column('id', true)] },
          { name: 'orders', columns: [column('id', true), column('buyer_id'), column('user_id')] },
        ],
        refs: [],
        groups: [],
      },
      diagnostics: [],
      enums: [],
    }),
    compute_layout: () => ({ positions: pos }),
    compute_scene: vi.fn(() => ({ positions: pos, tables: [], groups: [], edges: [] })),
    apply_command: vi.fn(base.apply_command),
    fk_target: vi.fn(() => target),
  } as unknown as WasmApi;
}

async function setup(col: string, target: FkTargetResult) {
  const transport = fakeTransport();
  const wasm = shopWasm(target);
  const { root, workbench } = mount(transport, wasm);
  transport.update(SOURCE);
  await frame();
  const parts = partsOf(workbench);
  const { s } = parts.inspector as unknown as { s: WorkbenchState };
  s.selection = ['orders'];
  s.openCol = col;
  s.openColTable = 'orders';
  parts.inspector.renderInspector();
  const commands = () => vi.mocked(wasm.apply_command).mock.calls.map(([, c]) => c as Command);
  const fkButton = () =>
    root.querySelector(`[data-act="toggle-flag"][data-col="${col}"][data-flag="fk"]`) as HTMLButtonElement;
  const options = () => Array.from(root.querySelectorAll<HTMLButtonElement>(`[data-act="${FK_PICK.ACT_CHOOSE}"]`));
  const filter = () => root.querySelector(`#${FK_PICK.INPUT_ID}`) as HTMLInputElement | null;
  return { root, s, wasm, parts, commands, fkButton, options, filter };
}

describe('botão FK do inspetor (#239)', () => {
  beforeEach(() => {
    installDomStubs();
    document.body.innerHTML = '';
    localStorage.setItem('dbmodeling.prefs', JSON.stringify({ lang: 'pt-BR' }));
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  it('nome sem destino abre a lista e só cria a relação com a tabela escolhida', async () => {
    const { commands, fkButton, options } = await setup('buyer_id', {
      kind: 'ambiguous',
      candidates: ['products', 'users'],
    });
    fkButton().click();
    expect(commands()).toEqual([]);
    expect(options().map((b) => b.dataset.to)).toEqual(['products', 'users']);
    options()[1].click();
    expect(commands()).toEqual([
      { action: 'add_fk_ref', payload: { table: 'orders', column: 'buyer_id', to_table: 'users' } },
    ]);
    expect(options()).toEqual([]);
  });

  it('filtro esconde as tabelas que não batem, Enter escolhe a primeira visível e Esc cancela', async () => {
    const { commands, fkButton, options, filter } = await setup('buyer_id', {
      kind: 'ambiguous',
      candidates: ['products', 'users'],
    });
    fkButton().click();
    const input = filter()!;
    expect(input).not.toBeNull();
    input.value = 'us';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    expect(options().filter((b) => !b.hidden).map((b) => b.dataset.to)).toEqual(['users']);
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(commands()).toEqual([
      { action: 'add_fk_ref', payload: { table: 'orders', column: 'buyer_id', to_table: 'users' } },
    ]);

    fkButton().click();
    filter()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(options()).toEqual([]);
    expect(commands()).toHaveLength(1);
  });

  it('nome que indica a tabela cria a relação direto, sem lista', async () => {
    const { commands, fkButton, options } = await setup('user_id', {
      kind: 'inferred',
      table: 'users',
      column: 'id',
    });
    fkButton().click();
    expect(options()).toEqual([]);
    expect(commands()).toEqual([
      { action: 'set_column_flag', payload: { table: 'orders', column: 'user_id', flag: 'fk', value: true } },
    ]);
  });

  it('sem destino possível (pk da própria tabela) mostra a dica de arrastar e não cria nada', async () => {
    const { root, commands, fkButton, options } = await setup('id', { kind: 'unavailable' });
    fkButton().click();
    expect(options()).toEqual([]);
    expect(commands()).toEqual([]);
    expect(root.textContent).toContain('Arraste da coluna até a tabela de destino para criar a FK');
  });

  it('trocar a tabela selecionada ou fechar a coluna limpa fkPick', async () => {
    const { root, s, parts, fkButton, options } = await setup('buyer_id', {
      kind: 'ambiguous',
      candidates: ['products', 'users'],
    });
    fkButton().click();
    expect(s.fkPick).not.toBeNull();
    expect(options()).toHaveLength(2);

    // fechar a coluna limpa fkPick
    const colToggle = () => root.querySelector('[data-act="toggle-col"][data-col="buyer_id"]') as HTMLElement;
    colToggle().click();
    expect(s.fkPick).toBeNull();
    expect(options()).toEqual([]);

    // reabrir coluna e seletor, então trocar de tabela
    colToggle().click();
    fkButton().click();
    expect(s.fkPick).not.toBeNull();
    s.selection = ['users'];
    parts.inspector.renderInspector();
    expect(s.fkPick).toBeNull();
    expect(options()).toEqual([]);
  });
});
