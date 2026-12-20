import { describe, expect, it } from 'vitest';
import { ELEMENT_KIND, type DiagramSelection } from '../shared/protocol.js';
import type { EditCommand } from './commands.js';
import { EDIT_ACTION } from './constants.js';
import { InspectorView } from './inspector.js';
import {
  COLUMN_MOVE,
  COLUMN_PRESETS,
  GROUP_NEW_VALUE,
  INSPECTOR_ATTR as A,
  INSPECTOR_CLS as C,
  INSPECTOR_ROLE as R,
  INSPECTOR_TEXT,
  type InspectorText,
  INSPECTOR_ACTION,
  INSPECTOR_FIELD,
  INSPECTOR_KEY_OF,
  COLUMN_FLAG,
} from './inspector-constants.js';
import { INSPECTOR_TEXT_EN } from './inspector-i18n.js';
import { FakeDocument, FakeElement } from './test/fakeDom.js';
import { loadRealParser } from './test/loadParser.js';

const FIXTURE = `Enum order_status {
  pending
  paid
}

Table users {
  id int [pk]
  email varchar(255) [not null]
  status order_status
}

Table orders {
  id int [pk]
  user_id int [not null]
  total numeric
  indexes {
    (id, total) [unique]
  }
}

Table tags {
  id int [pk]
}

Table posts {
  id int [pk]
}

Ref: orders.user_id > users.id
Ref: posts.id <> tags.id
`;

const parser = loadRealParser();
if (!parser) throw new Error('Wasm parser unavailable');

type Field = FakeElement & { value: string; checked: boolean };

function applyPatch(source: string, patch: { range: { start: { line: number; character: number }; end: { line: number; character: number } }; new_text: string }): string {
  const lines = source.split('\n');
  const off = (p: { line: number; character: number }) => lines.slice(0, p.line).reduce((n, l) => n + l.length + 1, 0) + p.character;
  return source.slice(0, off(patch.range.start)) + patch.new_text + source.slice(off(patch.range.end));
}

function setup(selection: DiagramSelection | null, source = FIXTURE, text: InspectorText = INSPECTOR_TEXT) {
  let current = source;
  const commands: EditCommand[] = [];
  const doc = new FakeDocument();
  const session = new parser!.Session();
  const palette = parser!.table_colors();
  const view = new InspectorView(
    doc as unknown as Document,
    {
      onCommand: (cmd) => {
        commands.push(cmd);
        current = applyPatch(current, parser!.apply_command(current, cmd));
      },
      onNewTable: () => undefined,
      onImportSql: () => undefined,
    },
    text
  );
  const render = (sel: DiagramSelection | null = selection) => view.render({ schema: session.analyze(current).schema, selection: sel, palette });
  render();
  const el = view.element as unknown as FakeElement;
  const field = (key: string) => el.findAll((e) => e.getAttribute(A.DATA_FIELD) === key)[0] as Field;
  const action = (name: string) => el.findAll((e) => e.getAttribute(A.DATA_ACTION) === name);
  return { el, view, render, field, action, commands, source: () => current };
}

const table = (name: string): DiagramSelection => ({ kind: ELEMENT_KIND.TABLE, name });

describe('Tipo: combobox com busca, como no Desktop', () => {
  it('o campo Tipo da coluna é um combobox e sugere os enums do esquema', () => {
    const ctx = setup(table('users'));
    ctx.action(INSPECTOR_ACTION.SELECT_COLUMN).find((b) => b.getAttribute(A.DATA_ITEM) === 'status')!.dispatch('click');
    const type = ctx.field(INSPECTOR_FIELD.COLUMN_TYPE);
    expect(type.getAttribute(A.ROLE)).toBe(R.COMBOBOX);
    expect(type.value).toBe('order_status');
    type.dispatch('focus');
    const listbox = ctx.el.findAll((e) => e.getAttribute(A.ROLE) === R.LISTBOX)[0];
    const values = listbox.findAll((e) => e.getAttribute(A.ROLE) === R.OPTION).map((o) => o.getAttribute(A.DATA_VALUE));
    expect(values).toContain('order_status');
    expect(values).toContain('uuid');
    expect(values).toContain('varchar(255)');
  });

  it('escolher uma sugestão com o mouse troca o tipo no texto, preservando o resto', () => {
    const ctx = setup(table('users'));
    const type = ctx.field(INSPECTOR_FIELD.COLUMN_TYPE);
    type.dispatch('focus');
    ctx.el.findAll((e) => e.getAttribute(A.DATA_VALUE) === 'uuid')[0].dispatch('mousedown');
    expect(ctx.commands.at(-1)).toMatchObject({ action: EDIT_ACTION.SET_COLUMN_TYPE, payload: { column: 'id', ty: 'uuid' } });
    expect(ctx.source()).toContain('id uuid [pk]');
  });

  it('digitação livre ainda vale (Enter)', () => {
    const ctx = setup(table('users'));
    const type = ctx.field(INSPECTOR_FIELD.COLUMN_TYPE);
    type.value = 'geometry(Point)';
    type.dispatch('input');
    type.dispatch('keydown', { key: 'Enter' });
    expect(ctx.source()).toContain('id geometry(Point) [pk]');
  });
});

describe('Predefinições de colunas', () => {
  it('há um botão por predefinição e cada um adiciona as colunas faltantes', () => {
    const ctx = setup(table('tags'));
    const buttons = ctx.action(INSPECTOR_ACTION.ADD_PRESET);
    expect(buttons.map((b) => b.getAttribute(A.DATA_ITEM))).toEqual(COLUMN_PRESETS.map((p) => p.id));
    buttons.find((b) => b.getAttribute(A.DATA_ITEM) === 'timestamps')!.dispatch('click');
    expect(ctx.commands.at(-1)).toMatchObject({ action: EDIT_ACTION.ADD_COLUMN_PRESET, payload: { table: 'tags', preset: 'timestamps' } });
    expect(ctx.source()).toContain('created_at');
  });
});

describe('FK de coluna', () => {
  it('a flag FK reflete as relações do esquema, mesmo sem [ref] inline', () => {
    const ctx = setup(table('orders'));
    ctx.action(INSPECTOR_ACTION.SELECT_COLUMN).find((b) => b.getAttribute(A.DATA_ITEM) === 'user_id')!.dispatch('click');
    expect(ctx.field(INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.FK)).checked).toBe(true);
    expect(ctx.field(INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.PK)).checked).toBe(false);
  });

  it('desligar a FK exclui a relação (e a coluna FK), como o Desktop', () => {
    const ctx = setup(table('orders'));
    ctx.action(INSPECTOR_ACTION.SELECT_COLUMN).find((b) => b.getAttribute(A.DATA_ITEM) === 'user_id')!.dispatch('click');
    const fk = ctx.field(INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.FK));
    fk.checked = false;
    fk.dispatch('change');
    expect(ctx.commands.at(-1)?.action).toBe(EDIT_ACTION.DELETE_REF);
    expect(ctx.source()).not.toContain('Ref: orders.user_id > users.id');
  });

  it('mostra a quem a coluna FK referencia', () => {
    const ctx = setup(table('orders'));
    ctx.action(INSPECTOR_ACTION.SELECT_COLUMN).find((b) => b.getAttribute(A.DATA_ITEM) === 'user_id')!.dispatch('click');
    expect(ctx.field(INSPECTOR_FIELD.COLUMN_REFERENCES).value).toBe('users.id');
  });
});

describe('Relações da tabela', () => {
  it('lista as relações de entrada e saída e exclui uma pela linha', () => {
    const ctx = setup(table('users'));
    const rows = ctx.el.byClass(C.RELATION_ROW);
    expect(rows).toHaveLength(1);
    expect(rows[0].textContent).toContain('orders.user_id');
    ctx.action(INSPECTOR_ACTION.DELETE_RELATION)[0].dispatch('click');
    expect(ctx.commands.at(-1)?.action).toBe(EDIT_ACTION.DELETE_REF);
    expect(ctx.source()).not.toContain('Ref: orders.user_id > users.id');
  });

  it('tabela sem relações mostra a dica', () => {
    const ctx = setup(table('tags'), 'Table tags {\n  id int [pk]\n}\n');
    expect(ctx.el.byClass(C.RELATION_ROW)).toHaveLength(0);
    expect(ctx.el.textContent).toContain(INSPECTOR_TEXT.RELATIONS_EMPTY);
  });
});

describe('Índices com chips de coluna', () => {
  it('alterna colunas do índice por chips e nunca deixa o índice sem colunas', () => {
    const ctx = setup(table('orders'));
    const chips = () => ctx.action(INSPECTOR_ACTION.INDEX_TOGGLE_COLUMN);
    expect(chips().map((c) => [c.getAttribute(A.DATA_ITEM), c.getAttribute(A.ARIA_PRESSED)])).toEqual([
      ['id', 'true'],
      ['user_id', 'false'],
      ['total', 'true'],
    ]);
    chips()[1].dispatch('click');
    expect(ctx.source()).toMatch(/\(id, total, user_id\)|\(id, user_id, total\)/);
    ctx.render();
    chips()[0].dispatch('click');
    ctx.render();
    chips()[2].dispatch('click');
    ctx.render();
    const count = ctx.commands.length;
    const remaining = chips().filter((c) => c.getAttribute(A.ARIA_PRESSED) === 'true');
    expect(remaining).toHaveLength(1);
    remaining[0].dispatch('click');
    expect(ctx.commands).toHaveLength(count);
  });
});

describe('Grupo', () => {
  it('"Novo grupo" cria um grupo com a tabela', () => {
    const ctx = setup(table('tags'));
    const select = ctx.field(INSPECTOR_FIELD.TABLE_GROUP);
    select.value = GROUP_NEW_VALUE;
    select.dispatch('change');
    expect(ctx.commands.at(-1)?.action).toBe(EDIT_ACTION.GROUP_TABLES);
    expect(ctx.source()).toContain('TableGroup');
  });
});

describe('Validação de nomes', () => {
  it('nome de tabela inválido não vira comando e mostra o erro no campo', () => {
    const ctx = setup(table('tags'));
    const name = ctx.field(INSPECTOR_FIELD.TABLE_NAME);
    name.value = 'meu nome';
    name.dispatch('change');
    expect(ctx.commands).toHaveLength(0);
    expect(name.getAttribute(A.ARIA_INVALID)).toBe('true');
    expect(name.value).toBe('tags');
    expect(ctx.el.findAll((e) => e.getAttribute(A.ROLE) === R.ALERT)[0].textContent).toBe(INSPECTOR_TEXT.INVALID_NAME);
  });

  it('nome válido depois do erro limpa o aviso e renomeia', () => {
    const ctx = setup(table('tags'));
    const name = ctx.field(INSPECTOR_FIELD.TABLE_NAME);
    name.value = 'a b';
    name.dispatch('change');
    name.value = 'etiquetas';
    name.dispatch('change');
    expect(ctx.commands.at(-1)?.action).toBe(EDIT_ACTION.RENAME_TABLE);
    expect(ctx.source()).toContain('Table etiquetas');
  });

  it('o aviso sai no idioma do webview', () => {
    const ctx = setup(table('tags'), FIXTURE, INSPECTOR_TEXT_EN);
    const name = ctx.field(INSPECTOR_FIELD.TABLE_NAME);
    name.value = 'x-y';
    name.dispatch('change');
    expect(ctx.el.findAll((e) => e.getAttribute(A.ROLE) === R.ALERT)[0].textContent).toBe(INSPECTOR_TEXT_EN.INVALID_NAME);
  });
});

describe('Enum', () => {
  it('lista as colunas que referenciam o enum', () => {
    const ctx = setup({ kind: ELEMENT_KIND.ENUM, name: 'order_status' });
    expect(ctx.el.textContent).toContain('users.status');
  });

  it('enum sem uso mostra a dica', () => {
    const ctx = setup({ kind: ELEMENT_KIND.ENUM, name: 'order_status' }, 'Enum order_status {\n  a\n}\n');
    expect(ctx.el.textContent).toContain(INSPECTOR_TEXT.ENUM_NOT_REFERENCED);
  });

  it('valor de enum inválido é recusado', () => {
    const ctx = setup({ kind: ELEMENT_KIND.ENUM, name: 'order_status' });
    const input = ctx.field(INSPECTOR_KEY_OF.enumValue(0));
    input.value = 'tem espaço';
    input.dispatch('change');
    expect(ctx.commands).toHaveLength(0);
    expect(input.getAttribute(A.ARIA_INVALID)).toBe('true');
  });
});

describe('Relação: tabela associativa', () => {
  const ref: DiagramSelection = { kind: ELEMENT_KIND.REF, name: 'posts.id → tags.id' };

  it('só relações N:N oferecem criar tabela associativa, com nome opcional inline', () => {
    const other = setup({ kind: ELEMENT_KIND.REF, name: 'orders.user_id → users.id' });
    expect(other.action(INSPECTOR_ACTION.JUNCTION_START)).toHaveLength(0);

    const ctx = setup(ref);
    const start = ctx.action(INSPECTOR_ACTION.JUNCTION_START);
    expect(start).toHaveLength(1);
    start[0].dispatch('click');
    const name = ctx.field(INSPECTOR_FIELD.JUNCTION_NAME);
    expect(name).toBeDefined();
    name.value = 'post_tags';
    ctx.action(INSPECTOR_ACTION.JUNCTION_CONFIRM)[0].dispatch('click');
    expect(ctx.commands.at(-1)).toMatchObject({
      action: EDIT_ACTION.CREATE_JUNCTION_TABLE,
      payload: { left_table: 'posts', right_table: 'tags', junction_name: 'post_tags' },
    });
    expect(ctx.source()).toContain('Table post_tags');
  });

  it('nome em branco deixa o núcleo sugerir; cancelar volta ao botão', () => {
    const ctx = setup(ref);
    ctx.action(INSPECTOR_ACTION.JUNCTION_START)[0].dispatch('click');
    ctx.action(INSPECTOR_ACTION.JUNCTION_CANCEL)[0].dispatch('click');
    expect(ctx.action(INSPECTOR_ACTION.JUNCTION_START)).toHaveLength(1);
    ctx.action(INSPECTOR_ACTION.JUNCTION_START)[0].dispatch('click');
    ctx.action(INSPECTOR_ACTION.JUNCTION_CONFIRM)[0].dispatch('click');
    expect(ctx.commands.at(-1)).toMatchObject({ payload: { junction_name: null } });
  });
});

describe('Adicionar coluna', () => {
  it('seleciona a coluna recém-criada', () => {
    const ctx = setup(table('tags'));
    ctx.action(INSPECTOR_ACTION.ADD_COLUMN)[0].dispatch('click');
    ctx.render();
    const active = ctx.el.byClass(C.COLUMN_ROW).filter((r) => (r.attrs.class ?? '').split(/\s+/).includes(C.LIST_ITEM_ACTIVE));
    expect(active).toHaveLength(1);
    expect(active[0].getAttribute(A.DATA_ITEM)).not.toBe('id');
  });
});

describe('Ordem das colunas', () => {
  const moveBtn = (ctx: ReturnType<typeof setup>, act: string, col: string) =>
    ctx.action(act).find((b) => b.getAttribute(A.DATA_ITEM) === col)!;

  it('desabilita nas pontas, emite move_column (-1/+1) e mantém o foco na mesma coluna', () => {
    const ctx = setup(table('users'));
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_UP, 'id').getAttribute(A.DISABLED)).toBe('');
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'id').getAttribute(A.DISABLED)).toBeNull();
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_UP, 'email').getAttribute(A.DISABLED)).toBeNull();
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'email').getAttribute(A.DISABLED)).toBeNull();
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_UP, 'status').getAttribute(A.DISABLED)).toBeNull();
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'status').getAttribute(A.DISABLED)).toBe('');

    // Move `email` para cima -> chega na ponta (índice 0); foco vai para o botão oposto (descer) da mesma coluna.
    moveBtn(ctx, COLUMN_MOVE.ACT_UP, 'email').dispatch('click');
    ctx.render();
    expect(ctx.commands.at(-1)).toEqual({
      action: EDIT_ACTION.MOVE_COLUMN,
      payload: { table: 'users', column: 'email', delta: -1 },
    });
    expect(ctx.el.ownerDocument.activeElement).toBe(moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'email'));

    // Move `email` para baixo -> volta ao meio (índice 1); foco permanece no botão descer da mesma coluna.
    moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'email').dispatch('click');
    ctx.render();
    expect(ctx.commands.at(-1)).toEqual({
      action: EDIT_ACTION.MOVE_COLUMN,
      payload: { table: 'users', column: 'email', delta: 1 },
    });
    expect(ctx.el.ownerDocument.activeElement).toBe(moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'email'));
  });

  it('desabilita subir e descer em colunas herdadas de TablePartial', () => {
    const src = `TablePartial audit {
  created_at timestamp
}

Table items {
  id int [pk]
  ~audit
  name varchar
}
`;
    const ctx = setup(table('items'), src);
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_UP, 'created_at').getAttribute(A.DISABLED)).toBe('');
    expect(moveBtn(ctx, COLUMN_MOVE.ACT_DOWN, 'created_at').getAttribute(A.DISABLED)).toBe('');
  });
});
