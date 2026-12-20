import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ACTION_ID, DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND, type DiagramSelection } from '../shared/protocol.js';
import type { EditCommand } from './commands.js';
import { CLS, DATA, EVENT, POINTER_BUTTON, RECORDS_PAGE_SIZE, SIDECAR, VIEW } from './constants.js';
import { InspectorView } from './inspector.js';
import { INSPECTOR_ATTR as A, INSPECTOR_ROLE as R, INSPECTOR_TEXT,
  INSPECTOR_ACTION,
  INSPECTOR_FIELD,
  INSPECTOR_KEY_OF,
} from './inspector-constants.js';
import { readShowLineage, withShowLineage } from './layout-sidecar.js';
import { DiagramApp } from './main.js';
import { FakeDocument, fakeRoot, type FakeElement } from './test/fakeDom.js';
import { loadRealParser } from './test/loadParser.js';

const loaded = loadRealParser();
if (!loaded) throw new Error('Wasm parser unavailable');
const parser = loaded;

const SOURCE = `// topo
TablePartial audit {
  created_at timestamp
}

Table raw_orders {
  id int [pk]
  amount int
}

Table sales [owner: 'time-a'] {
  ~audit
  id int [pk]
  total int [pii: 'no']

  records (id, total) {
    1, 10
    2, 20
  }
}

TableGroup mart [layer: 'gold'] {
  sales
}

Dep: raw_orders.amount -> sales.total
`;

type Pos = { line: number; character: number };
type Field = FakeElement & { value: string };

function applyPatch(source: string, patch: { range: { start: Pos; end: Pos }; new_text: string }): string {
  const lines = source.split('\n');
  const off = (p: Pos) => lines.slice(0, p.line).reduce((n, l) => n + l.length + 1, 0) + p.character;
  return source.slice(0, off(patch.range.start)) + patch.new_text + source.slice(off(patch.range.end));
}

function inspector(source = SOURCE, selection: DiagramSelection = { kind: ELEMENT_KIND.TABLE, name: 'sales' }) {
  let current = source;
  const session = new parser.Session();
  const view = new InspectorView(new FakeDocument() as unknown as Document, {
    onCommand: (cmd: EditCommand) => {
      current = applyPatch(current, parser.apply_command(current, cmd));
      render();
    },
    canApply: (cmd) => {
      try {
        parser.apply_command(current, cmd);
        return true;
      } catch {
        return false;
      }
    },
    onNewTable: () => undefined,
    onImportSql: () => undefined,
  });
  const render = () =>
    view.render({
      schema: session.analyze(current).schema,
      selection,
      palette: [],
      queryRecords: (table) => parser.query_records!(current, table, 0, RECORDS_PAGE_SIZE),
    });
  render();
  const el = view.element as unknown as FakeElement;
  const fields = (key: string) => el.findAll((e) => e.getAttribute(A.DATA_FIELD) === key) as Field[];
  const actions = (name: string) => el.findAll((e) => e.getAttribute(A.DATA_ACTION) === name);
  const change = (key: string, value: string) => {
    const field = fields(key)[0];
    field.value = value;
    field.dispatch('change');
  };
  const selectColumn = (name: string) =>
    actions(INSPECTOR_ACTION.SELECT_COLUMN).find((b) => b.getAttribute(A.DATA_ITEM) === name)!.dispatch('click');
  return { el, fields, actions, change, selectColumn, source: () => current };
}

describe('Properties: propriedades customizadas', () => {
  it('mostra e edita as propriedades da tabela e do grupo', () => {
    const ctx = inspector();
    expect(ctx.fields(INSPECTOR_KEY_OF.propertyKey('table'))[0].value).toBe('owner');
    expect(ctx.fields(INSPECTOR_KEY_OF.propertyKey('group'))[0].value).toBe('layer');

    ctx.change(INSPECTOR_KEY_OF.propertyValue('table'), 'time b');
    expect(ctx.source()).toContain("owner: 'time b'");
    ctx.change(INSPECTOR_KEY_OF.propertyKey('group'), 'zone');
    expect(ctx.source()).toContain("[zone: 'gold']");
    expect(ctx.source()).toContain('// topo');
  });

  it('adiciona e exclui propriedade', () => {
    const ctx = inspector();
    ctx.actions(INSPECTOR_KEY_OF.addProperty('table'))[0].dispatch('click');
    expect(ctx.fields(INSPECTOR_KEY_OF.propertyKey('table'))).toHaveLength(2);
    ctx.actions(INSPECTOR_KEY_OF.deleteProperty('table'))[0].dispatch('click');
    expect(ctx.fields(INSPECTOR_KEY_OF.propertyKey('table'))).toHaveLength(1);
    expect(ctx.source()).not.toContain('owner');
  });

  it('chave reservada volta ao valor anterior e mostra o erro no campo', () => {
    const ctx = inspector();
    ctx.change(INSPECTOR_KEY_OF.propertyKey('table'), 'note');
    expect(ctx.source()).toBe(SOURCE);
    expect(ctx.fields(INSPECTOR_KEY_OF.propertyKey('table'))[0].value).toBe('owner');
    expect(ctx.el.findAll((e) => e.getAttribute(A.ROLE) === R.ALERT)[0].textContent).toBe(INSPECTOR_TEXT.INVALID_PROPERTY_KEY);
  });

  it('a coluna selecionada tem as próprias propriedades', () => {
    const ctx = inspector();
    ctx.selectColumn('total');
    ctx.change(INSPECTOR_KEY_OF.propertyValue('column'), 'yes');
    expect(ctx.source()).toContain("pii: 'yes'");
  });
});

describe('Properties: Records e colunas herdadas', () => {
  it('edita célula, adiciona e exclui linha', () => {
    const ctx = inspector();
    expect(ctx.fields(INSPECTOR_KEY_OF.record(1, 1))[0].value).toBe('20');
    ctx.change(INSPECTOR_KEY_OF.record(1, 1), '25');
    expect(ctx.source()).toContain('2, 25');
    ctx.actions(INSPECTOR_ACTION.ADD_RECORD)[0].dispatch('click');
    expect(ctx.actions(INSPECTOR_ACTION.DELETE_RECORD)).toHaveLength(3);
    ctx.actions(INSPECTOR_ACTION.DELETE_RECORD)[0].dispatch('click');
    expect(ctx.source()).not.toContain('1, 10');
    expect(ctx.source()).toContain('2, 25');
  });

  it('tabela sem Records mostra o estado vazio', () => {
    const ctx = inspector(SOURCE, { kind: ELEMENT_KIND.TABLE, name: 'raw_orders' });
    expect(ctx.el.textContent).toContain(INSPECTOR_TEXT.RECORDS_EMPTY);
  });

  it('coluna herdada oferece remover do partial ou ocultar só na tabela', () => {
    const ctx = inspector();
    ctx.selectColumn('id');
    expect(ctx.actions(INSPECTOR_ACTION.DELETE_FROM_PARTIAL)).toHaveLength(0);
    ctx.selectColumn('created_at');
    expect(ctx.fields(INSPECTOR_FIELD.COLUMN_ORIGIN)[0].value).toBe('~audit');
    ctx.actions(INSPECTOR_ACTION.DELETE_FROM_PARTIAL)[0].dispatch('click');
    expect(ctx.source()).not.toContain('created_at');
  });
});

describe('diagrama: linhagem', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  function setup(layout: unknown = null) {
    const root = fakeRoot(1000, 600);
    const listeners = new Map<string, Array<(ev: unknown) => void>>();
    const win = {
      addEventListener: (type: string, cb: (ev: unknown) => void) => listeners.set(type, [...(listeners.get(type) ?? []), cb]),
    };
    const host = { postMessage: vi.fn() };
    const app = new DiagramApp(root as never, host, win as never, parser as never);
    app.start();
    const init = { type: DIAGRAM_EVENT.INIT, documentId: 'file:///a.dbml', version: 1, saved: true, title: 'a.dbml', source: SOURCE, layout };
    listeners.get('message')!.forEach((l) => l({ data: init }));
    const svg = () => root.children[0] as FakeElement;
    const lineage = () => svg().byClass(CLS.LINEAGE);
    const sent = (command: string) => host.postMessage.mock.calls.map((c) => c[0]).filter((m) => m.command === command);
    return { app, svg, lineage, sent };
  }

  it('desenha o Dep com tracejado e seta', () => {
    const [edge, ...rest] = setup().lineage();
    expect(rest).toHaveLength(0);
    expect(edge.getAttribute('aria-label')).toBe('Linhagem raw_orders.amount para sales.total');
    expect(edge.children).toHaveLength(2);
  });

  it('a ação oculta, grava no sidecar sem patch no DBML, e volta a mostrar', () => {
    const s = setup();
    s.app.runAction(ACTION_ID.TOGGLE_LINEAGE);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(s.lineage()).toHaveLength(0);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).at(-1).layout[SIDECAR.SHOW_LINEAGE]).toBe(false);
    expect(s.sent(DIAGRAM_COMMAND.APPLY_PATCH)).toHaveLength(0);

    s.app.runAction(ACTION_ID.TOGGLE_LINEAGE);
    vi.advanceTimersByTime(VIEW.SAVE_DEBOUNCE_MS);
    expect(s.lineage()).toHaveLength(1);
    expect(s.sent(DIAGRAM_COMMAND.SAVE_LAYOUT).at(-1).layout).not.toHaveProperty(SIDECAR.SHOW_LINEAGE);
  });

  it('respeita o sidecar ao abrir', () => {
    expect(setup({ [SIDECAR.SHOW_LINEAGE]: false }).lineage()).toHaveLength(0);
  });

  it('a linha acompanha o cartão durante o arrasto', () => {
    const s = setup();
    const path = () => s.lineage()[0].children[0].attrs.d;
    const before = path();
    const card = s.svg().byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === 'sales')!;
    const ptr = (type: string, clientX: number) =>
      s.svg().dispatch(type, { pointerId: 1, button: POINTER_BUTTON.PRIMARY, clientX, clientY: 0, target: card });
    ptr(EVENT.POINTER_DOWN, 0);
    ptr(EVENT.POINTER_MOVE, 80);
    expect(path()).not.toBe(before);
  });

  it('sidecar: visível é o padrão e as outras chaves ficam', () => {
    expect(readShowLineage(null)).toBe(true);
    expect(withShowLineage({ tables: {} }, false)).toEqual({ tables: {}, show_lineage: false });
    expect(withShowLineage({ tables: {}, show_lineage: false }, true)).toEqual({ tables: {} });
  });
});
