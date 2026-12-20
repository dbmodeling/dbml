import * as fs from 'node:fs';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ACTION_ID, DIAGRAM_COMMAND, DIAGRAM_EVENT, ELEMENT_KIND } from '../shared/protocol.js';
import { addEnum, addRef, addTable, deleteEnum, deleteRef, deleteTables, groupTables, ungroupTables } from './commands.js';
import { CLS, DATA, EVENT, NODE_KIND, POINTER_BUTTON } from './constants.js';
import { DiagramApp } from './main.js';
import { buildOutline } from './outline.js';
import { ScenePipeline } from './scene-pipeline.js';
import { fakeRoot } from './test/fakeDom.js';
import { loadRealParser, SAMPLE_DBML_PATH, SAMPLE_GROUPS, SAMPLE_TABLES } from './test/loadParser.js';

const parser = loadRealParser();

const SOURCE = [
  '// comentário que precisa sobreviver',
  'Table users {',
  '  id int [pk]',
  '}',
  '',
  'Table orders {',
  '  id int [pk]',
  '  user_id int',
  '}',
  '',
  'Enum status {',
  '  open',
  '  closed',
  '}',
  '',
  'Ref: orders.user_id > users.id',
  '',
].join('\n');

/** Aplica o patch devolvido pelo núcleo ao texto, como o host faria com o `WorkspaceEdit`. */
function applyPatch(source: string, patch: { range: { start: { line: number; character: number }; end: { line: number; character: number } }; new_text: string }): string {
  const lines = source.split('\n');
  const offset = (p: { line: number; character: number }) => lines.slice(0, p.line).reduce((n, l) => n + l.length + 1, 0) + p.character;
  return source.slice(0, offset(patch.range.start)) + patch.new_text + source.slice(offset(patch.range.end));
}

describe.skipIf(!parser)('núcleo Wasm real: cada ação vira patch textual mínimo', () => {
  const pipeline = () => new ScenePipeline(parser!);

  it('NewTable e NewEnum acrescentam um bloco e preservam o resto', () => {
    const p = pipeline();
    const table = p.applyCommand(SOURCE, addTable());
    expect(table.created_table).toBeTruthy();
    expect(applyPatch(SOURCE, table)).toBe(table.updated_source);
    expect(table.updated_source).toContain('// comentário que precisa sobreviver');
    expect(table.updated_source).toContain(`Table ${table.created_table}`);
    expect(table.new_text.length).toBeLessThan(SOURCE.length);

    const created = p.applyCommand(SOURCE, addEnum());
    expect(created.created_enum).toBeTruthy();
    expect(created.updated_source).toContain(`Enum ${created.created_enum}`);
  });

  it('DeleteSelection de tabela, enum e relação gera patches que removem só o alvo', () => {
    const p = pipeline();
    const noOrders = p.applyCommand(SOURCE, deleteTables(['orders']));
    expect(noOrders.updated_source).not.toContain('Table orders');
    expect(noOrders.updated_source).toContain('Table users');
    expect(noOrders.updated_source).toContain('// comentário');

    const noEnum = p.applyCommand(SOURCE, deleteEnum('status'));
    expect(noEnum.updated_source).not.toContain('Enum status');

    const noRef = p.applyCommand(SOURCE, deleteRef({ fromTable: 'orders', fromCol: 'user_id', toTable: 'users', toCol: 'id' }));
    expect(noRef.updated_source).not.toContain('Ref:');
    expect(noRef.updated_source).toContain('Table orders');
  });

  it('arrastar relação (add_ref): FK id_<origem> na tabela-alvo + Ref, como o Desktop', () => {
    const p = pipeline();
    const linked = p.applyCommand(SOURCE, addRef('orders', 'users'));
    expect(applyPatch(SOURCE, linked)).toBe(linked.updated_source);
    expect(linked.updated_source).toContain('id_orders int');
    expect(linked.updated_source).toContain('Ref: users.id_orders > orders.id');
    // relação que já existe (orders.user_id > users.id) não é duplicada
    expect(p.applyCommand(SOURCE, addRef('users', 'orders')).updated_source ?? SOURCE).toBe(SOURCE);
    expect(linked.updated_source).toContain('// comentário que precisa sobreviver');
  });

  it('relação por arraste (#307): coluna solta, PK única no cabeçalho e recusa sem PK única', () => {
    const p = pipeline();
    const src = 'Table pedidos {\n  id int [pk]\n  cliente_ref int\n}\n\nTable clientes {\n  cliente_id int [pk]\n  nome text\n}\n\nTable notas {\n  texto text\n}\n';
    const onCol = p.applyCommand(src, addRef('pedidos', 'clientes', 'cliente_ref', 'nome'));
    expect(applyPatch(src, onCol)).toBe(onCol.updated_source);
    expect(onCol.updated_source).toContain('Ref: pedidos.cliente_ref > clientes.nome');
    expect(onCol.updated_source).not.toContain('id_pedidos');
    const onHeader = p.applyCommand(src, addRef('pedidos', 'clientes', 'cliente_ref'));
    expect(onHeader.updated_source).toContain('Ref: pedidos.cliente_ref > clientes.cliente_id');
    expect(() => p.applyCommand(src, addRef('pedidos', 'notas', 'cliente_ref'))).toThrow(/notas/);
  });

  it('GroupSelection cria o grupo e Delete do grupo o desfaz', () => {
    const p = pipeline();
    const grouped = p.applyCommand(SOURCE, groupTables(['users', 'orders']));
    expect(grouped.updated_source).toMatch(/TableGroup \w+ \{/);
    const group = /TableGroup (\w+)/.exec(grouped.updated_source!)![1];

    const analysis = p.applyCommand(grouped.updated_source!, ungroupTables(['users', 'orders']));
    expect(analysis.updated_source).not.toContain('TableGroup');
    expect(group).toBeTruthy();
  });

  it('o outline do sample.dbml traz grupos, tabelas, enums e relações com operador', () => {
    const p = pipeline();
    p.compute(fs.readFileSync(SAMPLE_DBML_PATH, 'utf8'), null);
    const outline = buildOutline(p.analysis!);
    expect(outline.tables.map((t) => t.name).sort()).toEqual([...SAMPLE_TABLES]);
    expect(outline.groups.map((g) => g.name).sort()).toEqual([...SAMPLE_GROUPS]);
    expect(outline.refs.length).toBeGreaterThan(0);
    expect(outline.refs.every((r) => ['>', '<', '-', '<>'].includes(r.relation))).toBe(true);
    expect(outline.tables.find((t) => t.name === 'orders')?.group).toBe('sales');
  });

  it('o auto-layout do núcleo devolve posição para tabelas e enums', () => {
    const p = pipeline();
    const positions = p.autoLayout(SOURCE);
    expect(Object.keys(positions).sort()).toEqual(['enum:status', 'orders', 'users']);
  });
});

describe.skipIf(!parser)('DiagramApp com o núcleo Wasm real', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  function boot() {
    const root = fakeRoot(1000, 600);
    const listeners = new Map<string, Array<(ev: any) => void>>();
    const win = { addEventListener: (t: string, cb: (ev: any) => void) => listeners.set(t, [...(listeners.get(t) ?? []), cb]) };
    const host = { postMessage: vi.fn() };
    const app = new DiagramApp(root as never, host, win as never, parser as never);
    const dispatch = (data: unknown) => (listeners.get('message') ?? []).forEach((l) => l({ data }));
    app.start();
    dispatch({ type: DIAGRAM_EVENT.INIT, documentId: 'x', version: 1, saved: true, title: 'x', source: SOURCE, layout: null });
    const sent = (command: string) => host.postMessage.mock.calls.map((c) => c[0] as any).filter((m) => m.command === command);
    return { app, root, dispatch, sent };
  }

  it('NewTable pelo caminho completo: patch real, result, tabela nova selecionada', () => {
    const { app, root, dispatch, sent } = boot();
    app.runAction(ACTION_ID.NEW_TABLE);
    const [patch] = sent(DIAGRAM_COMMAND.APPLY_PATCH);
    expect(patch.patch.expected_source).toBe(SOURCE);
    expect(patch.patch.new_text).toContain('Table ');
    dispatch({ type: DIAGRAM_EVENT.RESULT, id: patch.id, version: 2 });
    const cards = root.children[0].byClass(CLS.CARD).filter((c) => c.attrs[DATA.KIND] === NODE_KIND.TABLE);
    expect(cards).toHaveLength(3);
    expect(sent(DIAGRAM_COMMAND.SELECTION_CHANGED).at(-1).selection.kind).toBe(ELEMENT_KIND.TABLE);
  });

  it('arrastar da alça orders.id até o cartão users manda o patch de relação do núcleo', () => {
    const { root, sent } = boot();
    const svg = root.children[0];
    const users = svg.byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === 'users')!;
    const orders = svg.byClass(CLS.CARD).find((c) => c.attrs[DATA.NAME] === 'orders')!;
    const port = orders.byClass(CLS.PORT)[0];
    const m = /translate\(([-\d.e]+)px, ([-\d.e]+)px\) scale\(([-\d.e]+)\)/.exec(svg.byClass(CLS.WORLD)[0].style.transform)!;
    const [panX, panY, zoom] = [Number(m[1]), Number(m[2]), Number(m[3])];
    const at = /translate\(([-\d.e]+), ([-\d.e]+)\)/.exec(users.attrs.transform)!;
    const over = { clientX: (Number(at[1]) + 20) * zoom + panX, clientY: (Number(at[2]) + 10) * zoom + panY };
    const base = { pointerId: 1, button: POINTER_BUTTON.PRIMARY, clientX: 0, clientY: 0 };
    svg.dispatch(EVENT.POINTER_DOWN, { ...base, target: port });
    svg.dispatch(EVENT.POINTER_MOVE, { ...base, ...over, target: svg });
    svg.dispatch(EVENT.POINTER_UP, { ...base, ...over, target: svg });
    const [patch] = sent(DIAGRAM_COMMAND.APPLY_PATCH);
    // issue 307: soltar no cabeçalho liga à PK única do destino, sem criar coluna
    const out = applyPatch(SOURCE, patch.patch);
    expect(out).toContain('Ref: orders.id > users.id');
    expect(out).not.toContain('id_orders');
  });

  it('clicar numa aresta publica a relação como "orders.user_id → users.id"', () => {
    const { root, sent } = boot();
    const edge = root.children[0].byClass(CLS.EDGE)[0];
    const down = { pointerId: 1, button: POINTER_BUTTON.PRIMARY, clientX: 0, clientY: 0, target: edge.children[0] };
    root.children[0].dispatch(EVENT.POINTER_DOWN, down);
    root.children[0].dispatch(EVENT.POINTER_UP, down);
    expect(sent(DIAGRAM_COMMAND.SELECTION_CHANGED).at(-1).selection).toEqual({ kind: ELEMENT_KIND.REF, name: 'orders.user_id → users.id' });
  });
});
