import { describe, expect, it } from 'vitest';
import { ELEMENT_KIND, type DiagramSelection } from '../shared/protocol.js';
import { InspectorView } from './inspector.js';
import { INSPECTOR_ATTR, INSPECTOR_CLS, INSPECTOR_TEXT, type InspectorText,
  INSPECTOR_ACTION,
  INSPECTOR_FIELD,
} from './inspector-constants.js';
import { INSPECTOR_TEXT_EN, inspectorTextFor } from './inspector-i18n.js';
import { FakeDocument, FakeElement } from './test/fakeDom.js';
import { loadRealParser } from './test/loadParser.js';

const FIXTURE = `TableGroup core {
  users
}

Table users {
  id int [pk]
  email varchar(255) [not null]
  name varchar
}
`;

const parser = loadRealParser();
if (!parser) throw new Error('Wasm parser unavailable');

function render(selection: DiagramSelection | null, text: InspectorText = INSPECTOR_TEXT) {
  const doc = new FakeDocument();
  const calls: string[] = [];
  const view = new InspectorView(
    doc as unknown as Document,
    { onCommand: (c) => calls.push(JSON.stringify(c)), onNewTable: () => calls.push(INSPECTOR_ACTION.NEW_TABLE), onImportSql: () => calls.push(INSPECTOR_ACTION.IMPORT_SQL) },
    text
  );
  const session = new parser!.Session();
  const palette = parser!.table_colors();
  view.render({ schema: session.analyze(FIXTURE).schema, selection, palette });
  return { el: view.element as unknown as FakeElement, calls, palette, session };
}

const byAttr = (root: FakeElement, attr: string, value: string) => root.findAll((e) => e.getAttribute(attr) === value);
const classes = (el: FakeElement) => (el.attrs.class ?? '').split(/\s+/);

describe('Properties de tabela, como a tela 1 do Figma', () => {
  const selection = { kind: ELEMENT_KIND.TABLE, name: 'users' } as const;

  it('cabeçalho: ícone, nome editável e o tipo "table"', () => {
    const { el } = render(selection, INSPECTOR_TEXT_EN);
    const header = el.byClass(INSPECTOR_CLS.ENTITY_HEADER)[0];
    expect(header).toBeDefined();
    expect(header.byClass(INSPECTOR_CLS.ENTITY_ICON)).toHaveLength(1);
    const name = byAttr(header, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_NAME)[0] as unknown as FakeElement & { value: string };
    expect(name.value).toBe('users');
    expect(header.byClass(INSPECTOR_CLS.ENTITY_KIND)[0].textContent).toBe('table');
  });

  it('campo Group com a descrição do Figma e o grupo atual selecionado', () => {
    const { el } = render(selection, INSPECTOR_TEXT_EN);
    expect(el.textContent).toContain('Group');
    expect(el.textContent).toContain('TableGroup this table belongs to.');
    const select = byAttr(el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_GROUP)[0] as unknown as FakeElement & { value: string };
    expect(select.value).toBe('core');
  });

  it('Header color mostra uma amostra por cor de TABLE_COLORS', () => {
    const { el, palette } = render(selection, INSPECTOR_TEXT_EN);
    expect(el.textContent).toContain('Header color');
    const swatches = byAttr(el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_COLOR);
    expect(swatches.map((s) => s.getAttribute(INSPECTOR_ATTR.DATA_COLOR))).toEqual([...palette]);
  });

  it('Note é um campo próprio', () => {
    const { el } = render(selection, INSPECTOR_TEXT_EN);
    expect(byAttr(el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_NOTE)).toHaveLength(1);
    expect(el.textContent).toContain('Note');
  });

  it('COLUMNS mostra a contagem, o nome e o tipo de cada coluna e o ícone de PK só na chave primária', () => {
    const { el } = render(selection, INSPECTOR_TEXT_EN);
    expect(el.textContent).toContain('Columns');
    expect(el.byClass(INSPECTOR_CLS.COUNT)[0].textContent).toBe('3');

    const rows = el.byClass(INSPECTOR_CLS.COLUMN_ROW);
    expect(rows).toHaveLength(3);
    expect(rows.map((r) => r.byClass(INSPECTOR_CLS.COLUMN_NAME)[0].textContent)).toEqual(['id', 'email', 'name']);
    expect(rows.map((r) => r.byClass(INSPECTOR_CLS.COLUMN_TYPE)[0].textContent)).toEqual(['int', 'varchar(255)', 'varchar']);
    expect(rows.map((r) => r.byClass(INSPECTOR_CLS.ICON_KEY).length)).toEqual([1, 0, 0]);
  });

  it('a linha da coluna é selecionável e marca a ativa', () => {
    const { el } = render(selection, INSPECTOR_TEXT_EN);
    const rows = () => el.byClass(INSPECTOR_CLS.COLUMN_ROW);
    expect(classes(rows()[0])).toContain(INSPECTOR_CLS.LIST_ITEM_ACTIVE);
    byAttr(rows()[1], INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.SELECT_COLUMN)[0].dispatch('click');
    expect(classes(rows()[1])).toContain(INSPECTOR_CLS.LIST_ITEM_ACTIVE);
    expect(classes(rows()[0])).not.toContain(INSPECTOR_CLS.LIST_ITEM_ACTIVE);
  });

  it('Add column é o botão primário', () => {
    const { el, calls } = render(selection, INSPECTOR_TEXT_EN);
    const add = byAttr(el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.ADD_COLUMN)[0];
    expect(add.textContent).toBe('Add column');
    expect(classes(add)).toContain(INSPECTOR_CLS.BUTTON_PRIMARY);
    add.dispatch('click');
    expect(calls).toHaveLength(1);
  });
});

describe('estado vazio, como a tela 3 do Figma', () => {
  it('texto, botão primário New table e link Import SQL DDL', () => {
    const { el, calls } = render(null, INSPECTOR_TEXT_EN);
    expect(el.textContent).toContain(INSPECTOR_TEXT_EN.EMPTY_HELP);
    const newTable = byAttr(el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.NEW_TABLE)[0];
    const importSql = byAttr(el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.IMPORT_SQL)[0];
    expect(newTable.textContent).toBe('New table');
    expect(importSql.textContent).toBe('Import SQL DDL');
    expect(classes(newTable)).toContain(INSPECTOR_CLS.BUTTON_PRIMARY);
    expect(classes(importSql)).toContain(INSPECTOR_CLS.BUTTON_LINK);
    newTable.dispatch('click');
    importSql.dispatch('click');
    expect(calls).toEqual([INSPECTOR_ACTION.NEW_TABLE, INSPECTOR_ACTION.IMPORT_SQL]);
  });
});

describe('textos pt-BR e en', () => {
  it('as duas línguas têm as mesmas chaves e nenhuma está vazia', () => {
    expect(Object.keys(INSPECTOR_TEXT_EN).sort()).toEqual(Object.keys(INSPECTOR_TEXT).sort());
    for (const text of [INSPECTOR_TEXT, INSPECTOR_TEXT_EN]) {
      for (const [key, value] of Object.entries(text)) expect(value, key).not.toBe('');
    }
  });

  it('escolhe pelo idioma do webview: pt* → pt-BR, o resto → en', () => {
    expect(inspectorTextFor('pt-br')).toBe(INSPECTOR_TEXT);
    expect(inspectorTextFor('pt')).toBe(INSPECTOR_TEXT);
    expect(inspectorTextFor('en')).toBe(INSPECTOR_TEXT_EN);
    expect(inspectorTextFor('de')).toBe(INSPECTOR_TEXT_EN);
    expect(inspectorTextFor('')).toBe(INSPECTOR_TEXT_EN);
  });

  it('em pt-BR o formulário usa os rótulos em português', () => {
    const { el } = render({ kind: ELEMENT_KIND.TABLE, name: 'users' }, INSPECTOR_TEXT);
    expect(el.textContent).toContain('TableGroup ao qual a tabela pertence.');
    expect(el.textContent).toContain('Cor do cabeçalho');
    expect(el.textContent).toContain('Adicionar coluna');
  });
});
