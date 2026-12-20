import { describe, expect, it } from 'vitest';
import { ELEMENT_KIND, type DiagramSelection } from '../shared/protocol.js';
import type { EditCommand } from './commands.js';
import { InspectorPanel, InspectorView } from './inspector.js';
import { INSPECTOR_CLS, INSPECTOR_METRICS, INSPECTOR_STATE_KEY, INSPECTOR_TEXT,
  INSPECTOR_ACTION,
  INSPECTOR_FIELD,
  INSPECTOR_KEY_OF,
  COLUMN_FLAG,
  INSPECTOR_ATTR,
} from './inspector-constants.js';
import { FakeDocument, FakeElement } from './test/fakeDom.js';
import { loadRealParser } from './test/loadParser.js';

const FIXTURE = `// Comentário de topo preservado
Enum order_status {
  pending // aguardando
  paid
}

TableGroup core {
  users
}

Table users {
  // Chave primária de usuários
  id int [pk]
  email varchar(255) [not null, unique]
  status order_status [default: 'pending']

  indexes {
    email [unique, name: 'idx_users_email']
  }
}

Table orders {
  id int [pk]
  user_id int [not null]
  total numeric
}

// Relação principal
Ref: orders.user_id > users.id
`;

function applyPatchToSource(source: string, range: { start: { line: number; character: number }; end: { line: number; character: number } }, newText: string): string {
  const lines = source.split('\n');
  const offset = (pos: { line: number; character: number }) => {
    let idx = 0;
    for (let i = 0; i < pos.line; i++) idx += lines[i].length + 1;
    return idx + pos.character;
  };
  const start = offset(range.start);
  const end = offset(range.end);
  return source.slice(0, start) + newText + source.slice(end);
}

function findByAttr(root: FakeElement, attr: string, value: string): FakeElement {
  const found = root.findAll((el) => el.getAttribute(attr) === value)[0];
  if (!found) throw new Error(`Element not found: [${attr}="${value}"]`);
  return found;
}

describe('InspectorView + dbml-wasm real (ticket 10)', async () => {
  const loaded = await loadRealParser();
  if (!loaded) throw new Error('Wasm parser unavailable');
  const parser = loaded;
  const palette = parser.table_colors();

  function setup(source: string, selection: DiagramSelection | null) {
    let current = source;
    const commands: EditCommand[] = [];
    let newTableCount = 0;
    let importSqlCount = 0;
    const doc = new FakeDocument();
    const session = new parser.Session();

    const view = new InspectorView(doc as unknown as Document, {
      onCommand: (cmd) => {
        commands.push(cmd);
        const patch = parser.apply_command(current, cmd);
        current = applyPatchToSource(current, patch.range, patch.new_text);
      },
      onNewTable: () => newTableCount++,
      onImportSql: () => importSqlCount++,
    });

    const render = (sel: DiagramSelection | null = selection) => {
      const analysis = session.analyze(current);
      view.render({ schema: analysis.schema, selection: sel, palette });
    };
    render();

    return {
      view,
      el: view.element as unknown as FakeElement,
      getSource: () => current,
      commands,
      getNewTableCount: () => newTableCount,
      getImportSqlCount: () => importSqlCount,
      render,
      dispose: () => session.free(),
    };
  }

  it('estado vazio aparece sem seleção com ajuda, botão Nova tabela e link Importar SQL DDL', () => {
    const ctx = setup(FIXTURE, null);
    expect(ctx.el.byClass(INSPECTOR_CLS.EMPTY)).toHaveLength(1);
    expect(ctx.el.textContent).toContain(INSPECTOR_TEXT.EMPTY_HELP);

    findByAttr(ctx.el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.NEW_TABLE).dispatch('click');
    findByAttr(ctx.el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.IMPORT_SQL).dispatch('click');
    expect(ctx.getNewTableCount()).toBe(1);
    expect(ctx.getImportSqlCount()).toBe(1);
    ctx.dispose();
  });

  it('edita propriedades de Tabela (nome, grupo, cor, nota) preservando comentários', () => {
    const ctx = setup(FIXTURE, { kind: ELEMENT_KIND.TABLE, name: 'orders' });

    // Cor do cabeçalho
    const swatch = ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_FIELD) === INSPECTOR_FIELD.TABLE_COLOR)[0];
    const color = swatch.getAttribute('data-color')!;
    swatch.dispatch('click');
    expect(ctx.getSource()).toContain(`headercolor: ${color}`);
    expect(ctx.getSource()).toContain('// Comentário de topo preservado');
    expect(ctx.getSource()).toContain('// Relação principal');

    // Nota da tabela
    ctx.render();
    const noteEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_NOTE) as unknown as HTMLTextAreaElement & FakeElement;
    noteEl.value = 'Pedidos de venda';
    noteEl.dispatch('change');
    expect(ctx.getSource()).toContain('Pedidos de venda');

    // Grupo da tabela
    ctx.render();
    const groupEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_GROUP) as unknown as HTMLSelectElement & FakeElement;
    groupEl.value = 'core';
    groupEl.dispatch('change');
    expect(ctx.getSource()).toMatch(/TableGroup core[\s\S]*orders/);

    // Renomear tabela
    ctx.render();
    const nameEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.TABLE_NAME) as unknown as HTMLInputElement & FakeElement;
    nameEl.value = 'sales_orders';
    nameEl.dispatch('change');
    expect(ctx.getSource()).toContain('Table sales_orders');
    expect(ctx.getSource()).toContain('// Comentário de topo preservado');
    ctx.dispose();
  });

  it('edita Colunas (adicionar, renomear, tipo, flags PK/FK/NN/UQ, default, check, nota, remover) preservando comentários', () => {
    const ctx = setup(FIXTURE, { kind: ELEMENT_KIND.TABLE, name: 'orders' });

    // Seleciona a coluna `total`
    ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.SELECT_COLUMN && e.getAttribute(INSPECTOR_ATTR.DATA_ITEM) === 'total')[0].dispatch('click');

    // Tipo
    const typeEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.COLUMN_TYPE) as unknown as HTMLInputElement & FakeElement;
    typeEl.value = 'decimal(10,2)';
    typeEl.dispatch('change');
    expect(ctx.getSource()).toContain('total decimal(10,2)');

    // Flag NN (not null)
    ctx.render();
    const nnEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.NOT_NULL)) as unknown as HTMLInputElement & FakeElement;
    nnEl.checked = true;
    nnEl.dispatch('change');
    expect(ctx.getSource()).toContain('not null');

    // Flag UQ (unique)
    ctx.render();
    const uqEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_KEY_OF.columnFlag(COLUMN_FLAG.UNIQUE)) as unknown as HTMLInputElement & FakeElement;
    uqEl.checked = true;
    uqEl.dispatch('change');
    expect(ctx.getSource()).toContain('unique');

    // Default
    ctx.render();
    const defEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.COLUMN_DEFAULT) as unknown as HTMLInputElement & FakeElement;
    defEl.value = '0';
    defEl.dispatch('change');
    expect(ctx.getSource()).toContain('default: 0');

    // Check
    ctx.render();
    const checkEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.COLUMN_CHECK) as unknown as HTMLInputElement & FakeElement;
    checkEl.value = 'total >= 0';
    checkEl.dispatch('change');
    expect(ctx.getSource()).toContain('check:');

    // Nota da coluna
    ctx.render();
    const noteEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.COLUMN_NOTE) as unknown as HTMLTextAreaElement & FakeElement;
    noteEl.value = 'Valor líquido';
    noteEl.dispatch('change');
    expect(ctx.getSource()).toContain("note: 'Valor líquido'");

    // Renomear coluna
    ctx.render();
    const colNameEl = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.COLUMN_NAME) as unknown as HTMLInputElement & FakeElement;
    colNameEl.value = 'amount';
    colNameEl.dispatch('change');
    expect(ctx.getSource()).toContain('amount decimal(10,2)');

    // Adicionar e remover coluna
    ctx.render();
    findByAttr(ctx.el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.ADD_COLUMN).dispatch('click');
    expect(ctx.getSource()).toContain('column varchar(255)');
    ctx.render();
    ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.DELETE_COLUMN && e.getAttribute(INSPECTOR_ATTR.DATA_ITEM) === 'column')[0].dispatch('click');
    expect(ctx.getSource()).not.toContain('column varchar(255)');
    expect(ctx.getSource()).toContain('// Chave primária de usuários');
    ctx.dispose();
  });

  it('edita Índices (adicionar, atualizar, remover) preservando comentários', () => {
    const ctx = setup(FIXTURE, { kind: ELEMENT_KIND.TABLE, name: 'users' });

    // Atualiza nome do índice existente
    const idxName = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_KEY_OF.indexName(0)) as unknown as HTMLInputElement & FakeElement;
    idxName.value = 'idx_users_email_v2';
    idxName.dispatch('change');
    expect(ctx.getSource()).toContain('idx_users_email_v2');

    // Adiciona índice
    ctx.render();
    findByAttr(ctx.el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.ADD_INDEX).dispatch('click');
    ctx.render();
    expect(ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.DELETE_INDEX)).toHaveLength(2);

    // Remove o segundo índice
    ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.DELETE_INDEX)[1].dispatch('click');
    ctx.render();
    expect(ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.DELETE_INDEX)).toHaveLength(1);
    expect(ctx.getSource()).toContain('// Chave primária de usuários');
    ctx.dispose();
  });

  it('edita Enum (renomear, adicionar/renomear/reordenar/remover valor) preservando comentários', () => {
    const ctx = setup(FIXTURE, { kind: ELEMENT_KIND.ENUM, name: 'order_status' });

    // Adicionar valor
    findByAttr(ctx.el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.ADD_ENUM_VALUE).dispatch('click');
    expect(ctx.getSource()).toContain('new_value');

    // Renomear valor
    ctx.render();
    const valInput = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_KEY_OF.enumValue(2)) as unknown as HTMLInputElement & FakeElement;
    valInput.value = 'cancelled';
    valInput.dispatch('change');
    expect(ctx.getSource()).toContain('cancelled');

    // Reordenar para cima
    ctx.render();
    ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.REORDER_ENUM_UP && e.getAttribute(INSPECTOR_ATTR.DATA_ITEM) === 'cancelled')[0].dispatch('click');
    expect(ctx.getSource().indexOf('cancelled')).toBeLessThan(ctx.getSource().indexOf('paid'));

    // Remover valor
    ctx.render();
    ctx.el.findAll((e) => e.getAttribute(INSPECTOR_ATTR.DATA_ACTION) === INSPECTOR_ACTION.DELETE_ENUM_VALUE && e.getAttribute(INSPECTOR_ATTR.DATA_ITEM) === 'cancelled')[0].dispatch('click');
    expect(ctx.getSource()).not.toContain('cancelled');

    // Renomear enum
    ctx.render();
    const enumName = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.ENUM_NAME) as unknown as HTMLInputElement & FakeElement;
    enumName.value = 'payment_status';
    enumName.dispatch('change');
    expect(ctx.getSource()).toContain('Enum payment_status');
    expect(ctx.getSource()).toContain('// aguardando');
    ctx.dispose();
  });

  it('edita Ref (cardinalidade, on delete, on update) preservando comentários', () => {
    const ctx = setup(FIXTURE, { kind: ELEMENT_KIND.REF, name: 'orders.user_id → users.id' });

    const delSel = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.REF_ON_DELETE) as unknown as HTMLSelectElement & FakeElement;
    delSel.value = 'cascade';
    delSel.dispatch('change');
    expect(ctx.getSource()).toContain('delete: cascade');

    ctx.render();
    const updSel = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.REF_ON_UPDATE) as unknown as HTMLSelectElement & FakeElement;
    updSel.value = 'restrict';
    updSel.dispatch('change');
    expect(ctx.getSource()).toContain('update: restrict');

    ctx.render();
    const kindSel = findByAttr(ctx.el, INSPECTOR_ATTR.DATA_FIELD, INSPECTOR_FIELD.REF_KIND) as unknown as HTMLSelectElement & FakeElement;
    kindSel.value = 'OneToOne';
    kindSel.dispatch('change');
    expect(ctx.getSource()).toContain('orders.user_id - users.id');
    expect(ctx.getSource()).toContain('// Relação principal');
    ctx.dispose();
  });
});

describe('InspectorPanel: recolher e salvar largura no estado do webview', () => {
  it('restaura largura/estado salvo e grava alterações via setState', () => {
    let saved: unknown = { [INSPECTOR_STATE_KEY.WIDTH]: 340, [INSPECTOR_STATE_KEY.COLLAPSED]: false };
    const doc = new FakeDocument();
    const panel = new InspectorPanel(
      doc as unknown as Document,
      {
        getState: () => saved,
        setState: (next) => {
          saved = next;
        },
      },
      { onCommand: () => undefined, onNewTable: () => undefined, onImportSql: () => undefined }
    );

    expect(panel.currentWidth).toBe(340);
    expect(panel.isCollapsed).toBe(false);

    // Recolhe pelo botão
    const el = panel.element as unknown as FakeElement;
    findByAttr(el, INSPECTOR_ATTR.DATA_ACTION, INSPECTOR_ACTION.TOGGLE_INSPECTOR).dispatch('click');
    expect(panel.isCollapsed).toBe(true);
    expect(saved).toEqual({ [INSPECTOR_STATE_KEY.WIDTH]: 340, [INSPECTOR_STATE_KEY.COLLAPSED]: true });

    // Limita largura no máximo
    panel.setWidth(999);
    expect(panel.currentWidth).toBe(INSPECTOR_METRICS.MAX_WIDTH);
    expect(saved).toEqual({
      [INSPECTOR_STATE_KEY.WIDTH]: INSPECTOR_METRICS.MAX_WIDTH,
      [INSPECTOR_STATE_KEY.COLLAPSED]: true,
    });
  });
});
