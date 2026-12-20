import { describe, expect, it, vi } from 'vitest';
import { ELEMENT_KIND } from '../shared/protocol.js';
import type { EditCommand } from './commands.js';
import { EDIT_ACTION } from './constants.js';
import { InspectorView, type FkTargetResult } from './inspector.js';
import { FK_PICK, INSPECTOR_ATTR as A, INSPECTOR_TEXT,
  INSPECTOR_ACTION,
  INSPECTOR_KEY_OF,
  COLUMN_FLAG,
} from './inspector-constants.js';
import type { SceneAnalysis } from './scene-types.js';
import { FakeDocument, type FakeElement } from './test/fakeDom.js';

/** #239: ligar FK nunca chuta a primeira tabela; pergunta o destino quando o nome não o indica. */
const col = (name: string, pk = false) => ({ name, ty: 'int', pk });
const SCHEMA: SceneAnalysis['schema'] = {
  tables: [
    { name: 'products', columns: [col('id', true)] },
    { name: 'users', columns: [col('id', true)] },
    { name: 'orders', columns: [col('id', true), col('buyer_id'), col('user_id')] },
  ],
  groups: [],
  refs: [],
};

type Field = FakeElement & { value: string; checked: boolean };

function setup(column: string, target: FkTargetResult) {
  const commands: EditCommand[] = [];
  const doc = new FakeDocument();
  const view = new InspectorView(doc as unknown as Document, {
    onCommand: (cmd) => commands.push(cmd),
    onNewTable: () => undefined,
    onImportSql: () => undefined,
  });
  const fkTarget = vi.fn(() => target);
  const render = () =>
    view.render({ schema: SCHEMA, selection: { kind: ELEMENT_KIND.TABLE, name: 'orders' }, palette: [], fkTarget });
  render();
  const el = view.element as unknown as FakeElement;
  const byAction = (name: string) => el.findAll((e) => e.getAttribute(A.DATA_ACTION) === name);
  const field = (key: string) => el.findAll((e) => e.getAttribute(A.DATA_FIELD) === key)[0] as Field | undefined;
  byAction(INSPECTOR_ACTION.SELECT_COLUMN).find((b) => b.getAttribute(A.DATA_ITEM) === column)!.dispatch('click');
  const checkFk = () => {
    const fk = field(INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.FK))!;
    fk.checked = true;
    fk.dispatch('change');
  };
  const options = () => byAction(FK_PICK.ACT_CHOOSE).map((b) => b.getAttribute(A.DATA_VALUE));
  return { doc, el, commands, fkTarget, byAction, field, checkFk, options };
}

describe('FK no inspetor do VS Code (#239)', () => {
  it('nome sem destino abre a lista; só a tabela escolhida vira relação', () => {
    const ctx = setup('buyer_id', { kind: 'ambiguous', candidates: ['products', 'users'] });
    ctx.checkFk();
    expect(ctx.fkTarget).toHaveBeenCalledWith('orders', 'buyer_id');
    expect(ctx.commands).toEqual([]);
    expect(ctx.options()).toEqual(['products', 'users']);
    ctx.byAction(FK_PICK.ACT_CHOOSE)[1].dispatch('click');
    expect(ctx.commands).toEqual([
      { action: EDIT_ACTION.ADD_FK_REF, payload: { table: 'orders', column: 'buyer_id', to_table: 'users' } },
    ]);
    expect(ctx.options()).toEqual([]);
  });

  it('filtro reduz a lista, Enter escolhe a primeira e Esc cancela sem criar nada', () => {
    const ctx = setup('buyer_id', { kind: 'ambiguous', candidates: ['products', 'users'] });
    ctx.checkFk();
    const filter = ctx.field(FK_PICK.FIELD)!;
    filter.value = 'us';
    filter.dispatch('input');
    expect(ctx.options()).toEqual(['users']);
    filter.dispatch('keydown', { key: 'Escape' });
    expect(ctx.options()).toEqual([]);
    expect(ctx.commands).toEqual([]);

    ctx.checkFk();
    const again = ctx.field(FK_PICK.FIELD)!;
    again.value = 'prod';
    again.dispatch('input');
    again.dispatch('keydown', { key: 'Enter' });
    expect(ctx.commands).toEqual([
      { action: EDIT_ACTION.ADD_FK_REF, payload: { table: 'orders', column: 'buyer_id', to_table: 'products' } },
    ]);
  });

  it('nome que indica a tabela cria a relação direto', () => {
    const ctx = setup('user_id', { kind: 'inferred', table: 'users', column: 'id' });
    ctx.checkFk();
    expect(ctx.options()).toEqual([]);
    expect(ctx.commands).toEqual([
      { action: EDIT_ACTION.SET_COLUMN_FLAG, payload: { table: 'orders', column: 'user_id', flag: 'fk', value: true } },
    ]);
  });

  it('pk da própria tabela: dica de arrastar, sem lista e sem comando', () => {
    const ctx = setup('id', { kind: 'unavailable' });
    ctx.checkFk();
    expect(ctx.options()).toEqual([]);
    expect(ctx.commands).toEqual([]);
    expect(ctx.el.textContent).toContain(INSPECTOR_TEXT.FK_PICK_DRAG_HINT);
  });

  it('cancelar o seletor (Esc ou botão Cancelar) devolve o foco ao checkbox FK', () => {
    const ctx = setup('buyer_id', { kind: 'ambiguous', candidates: ['products', 'users'] });
    ctx.checkFk();
    ctx.field(FK_PICK.FIELD)!.dispatch('keydown', { key: 'Escape' });
    expect(ctx.doc.activeElement).toBe(ctx.field(INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.FK)));

    ctx.checkFk();
    ctx.byAction(FK_PICK.ACT_CANCEL)[0].dispatch('click');
    expect(ctx.doc.activeElement).toBe(ctx.field(INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.FK)));
  });
});
