import { describe, expect, it } from 'vitest';
import { ELEMENT_KIND, type DiagramOutline } from '../shared/protocol.js';
import type { SavedConnection, SortedConnectionsView } from '../shared/saved-types.js';
import { SAVED_CONN_TEXT_EN, SAVED_CONN_TEXT_PT, TREE_NODE_KIND } from './constants.js';
import { buildProblemsModel, buildRelationshipsModel, buildSavedConnectionsModel, buildSchemaModel } from './treeModel.js';

const outline: DiagramOutline = {
  groups: [
    { name: 'billing', tables: ['orders', 'invoices'] },
    { name: 'empty', tables: [] },
  ],
  tables: [
    { name: 'users', columns: [{ name: 'id', type: 'int', pk: true }, { name: 'email', type: 'text' }] },
    { name: 'orders', group: 'billing', columns: [{ name: 'id', type: 'int' }, { name: 'user_id', type: 'int' }, { name: 'total', type: 'numeric' }] },
    { name: 'invoices', columns: [{ name: 'id', type: 'int' }] },
  ],
  enums: [{ name: 'status', values: ['open', 'closed'] }],
  refs: [
    { from: { table: 'orders', columns: ['user_id'] }, to: { table: 'users', columns: ['id'] }, relation: '>' },
    { name: 'fk_inv', from: { table: 'invoices', columns: ['a', 'b'] }, to: { table: 'orders', columns: ['x', 'y'] }, relation: '-' },
  ],
};

describe('buildSchemaModel', () => {
  it('monta grupos, tabelas sem grupo e a pasta de enums, nessa ordem', () => {
    const { roots } = buildSchemaModel(outline);
    expect(roots.map((n) => [n.kind, n.label])).toEqual([
      [TREE_NODE_KIND.GROUP, 'billing'],
      [TREE_NODE_KIND.GROUP, 'empty'],
      [TREE_NODE_KIND.TABLE, 'users'],
      [TREE_NODE_KIND.ENUMS_FOLDER, 'Enums'],
    ]);
  });

  it('as tabelas do grupo (por `group` ou pela lista do grupo) ficam sob ele, com nº de colunas', () => {
    const { roots } = buildSchemaModel(outline);
    const billing = roots[0];
    expect(billing.children.map((n) => [n.label, n.description])).toEqual([
      ['orders', '3 colunas'],
      ['invoices', '1 coluna'],
    ]);
    expect(roots[2].description).toBe('2 colunas');
  });

  it('grupos mostram "N tabelas" (singular com 1, "0 tabelas" quando vazio)', () => {
    const { roots } = buildSchemaModel(outline);
    expect(roots.slice(0, 2).map((n) => [n.label, n.description])).toEqual([
      ['billing', '2 tabelas'],
      ['empty', '0 tabelas'],
    ]);
    const one = buildSchemaModel({ groups: [{ name: 'g', tables: ['a'] }], tables: [{ name: 'a', group: 'g', columns: [] }], enums: [], refs: [] });
    expect(one.roots[0].description).toBe('1 tabela');
    expect(one.roots[0].children[0].description).toBe('0 colunas');
  });

  it('valores do enum aparecem como "N valores"', () => {
    const folder = buildSchemaModel(outline).roots[3];
    expect(folder.children[0].description).toBe('2 valores');
  });

  it('enums ficam na pasta Enums', () => {
    const folder = buildSchemaModel(outline).roots[3];
    expect(folder.children.map((n) => [n.kind, n.label])).toEqual([[TREE_NODE_KIND.ENUM, 'status']]);
  });

  it('omite a pasta Enums quando não há enums', () => {
    const { roots } = buildSchemaModel({ ...outline, enums: [] });
    expect(roots.some((n) => n.kind === TREE_NODE_KIND.ENUMS_FOLDER)).toBe(false);
  });

  it('find acha o nó do elemento e o pai aponta para o grupo/pasta', () => {
    const model = buildSchemaModel(outline);
    const orders = model.find({ kind: ELEMENT_KIND.TABLE, name: 'orders' });
    expect(orders?.parent?.label).toBe('billing');
    const status = model.find({ kind: ELEMENT_KIND.ENUM, name: 'status' });
    expect(status?.parent?.kind).toBe(TREE_NODE_KIND.ENUMS_FOLDER);
    expect(model.find({ kind: ELEMENT_KIND.TABLE, name: 'ghost' })).toBeUndefined();
    expect(model.find({ kind: ELEMENT_KIND.REF, name: 'x' })).toBeUndefined();
  });

  it('nós de grupo e pasta não correspondem a elemento do diagrama', () => {
    const { roots } = buildSchemaModel(outline);
    expect(roots[0].element).toBeUndefined();
    expect(roots[3].element).toBeUndefined();
    expect(roots[2].element).toEqual({ kind: ELEMENT_KIND.TABLE, name: 'users' });
  });

  it('ids são únicos', () => {
    const ids: string[] = [];
    const walk = (nodes: readonly { id: string; children: readonly any[] }[]) => nodes.forEach((n) => (ids.push(n.id), walk(n.children)));
    walk(buildSchemaModel(outline).roots);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe('buildRelationshipsModel', () => {
  it('rotula cada ref como `orders.user_id → users.id` e agrupa colunas compostas', () => {
    const { roots } = buildRelationshipsModel(outline);
    expect(roots.map((n) => n.label)).toEqual(['orders.user_id → users.id', 'invoices.(a, b) → orders.(x, y)']);
    expect(roots[0].description).toBe('>');
  });

  it('o elemento da ref usa o nome da ref, ou o rótulo quando não tem nome', () => {
    const { roots } = buildRelationshipsModel(outline);
    expect(roots[0].element).toEqual({ kind: ELEMENT_KIND.REF, name: 'orders.user_id → users.id' });
    expect(roots[1].element).toEqual({ kind: ELEMENT_KIND.REF, name: 'fk_inv' });
  });

  it('find localiza a ref pelo nome do elemento', () => {
    const model = buildRelationshipsModel(outline);
    expect(model.find({ kind: ELEMENT_KIND.REF, name: 'fk_inv' })?.label).toContain('invoices');
  });
});

describe('buildProblemsModel', () => {
  const problems = [
    { severity: 'error', message: 'unexpected token', range: { start: { line: 2, character: 4 }, end: { line: 2, character: 9 } } },
    { severity: 'warning', message: 'tabela sem pk', range: { start: { line: 0, character: 0 }, end: { line: 0, character: 5 } } },
    { severity: 'information', message: 'dica', range: { start: { line: 7, character: 1 }, end: { line: 7, character: 2 } } },
  ];

  it('uma linha por diagnóstico, na ordem recebida, com a linha 1-based como descrição', () => {
    const { roots } = buildProblemsModel(problems);
    expect(roots.map((n) => [n.kind, n.label, n.description])).toEqual([
      [TREE_NODE_KIND.PROBLEM, 'unexpected token', 'linha 3'],
      [TREE_NODE_KIND.PROBLEM, 'tabela sem pk', 'linha 1'],
      [TREE_NODE_KIND.PROBLEM, 'dica', 'linha 8'],
    ]);
  });

  it('guarda a severidade (desconhecida vira info) e o intervalo para abrir no texto', () => {
    const { roots } = buildProblemsModel(problems);
    expect(roots.map((n) => n.problem?.severity)).toEqual(['error', 'warning', 'info']);
    expect(roots[0].problem?.range).toEqual({ start: { line: 2, character: 4 }, end: { line: 2, character: 9 } });
  });

  it('ids são únicos mesmo com mensagens repetidas', () => {
    const dup = [problems[0], problems[0]];
    const ids = buildProblemsModel(dup).roots.map((n) => n.id);
    expect(new Set(ids).size).toBe(2);
  });

  it('sem diagnósticos a árvore é vazia', () => {
    expect(buildProblemsModel([]).roots).toEqual([]);
  });
});

describe('buildSavedConnectionsModel', () => {
  const makeConn = (overrides: Partial<SavedConnection> = {}): SavedConnection => ({
    id: 'c1',
    name: 'Local',
    group: null,
    dialect: 'postgres',
    host: 'localhost',
    port: 5432,
    database: 'shop',
    user: 'app',
    path: '',
    schemas: [],
    tls: 'auto',
    trust_server_certificate: false,
    password_saved: true,
    rev: 1,
    ...overrides,
  });

  it('sem grupos a lista é plana (sem cabeçalho Sem grupo), mostrando host/db, em uso e TLS fraco', () => {
    const view: SortedConnectionsView = {
      groups: [],
      ungrouped: [
        makeConn({ id: 'c1', name: 'Local', host: 'localhost' }),
        makeConn({ id: 'c2', name: 'Prod', host: 'db.prod.internal', tls: 'disable', password_saved: false }),
      ],
    };
    const { roots } = buildSavedConnectionsModel(view, { inUseConnectionId: 'c1', text: SAVED_CONN_TEXT_PT });
    expect(roots.map((n) => [n.kind, n.label])).toEqual([
      [TREE_NODE_KIND.CONNECTION, 'Local'],
      [TREE_NODE_KIND.CONNECTION, 'Prod'],
    ]);
    expect(roots[0].description).toContain('app@localhost:5432/shop');
    expect(roots[0].description).toContain('em uso');
    expect(roots[0].inUse).toBe(true);
    expect(roots[0].weakTls).toBe(false);
    expect(roots[1].description).toContain('TLS fraco');
    expect(roots[1].weakTls).toBe(true);
  });

  it('com grupos exibe grupos e Sem grupo no fim', () => {
    const view: SortedConnectionsView = {
      groups: [
        {
          group: { id: 'g1', name: 'Dev', collapsed: false, rev: 1 },
          connections: [makeConn({ id: 'c1', name: 'Dev DB', group: 'g1' })],
        },
      ],
      ungrouped: [makeConn({ id: 'c2', name: 'Avulsa' })],
    };
    const { roots } = buildSavedConnectionsModel(view, { text: SAVED_CONN_TEXT_EN });
    expect(roots.map((n) => [n.kind, n.label])).toEqual([
      [TREE_NODE_KIND.CONNECTION_GROUP, 'Dev'],
      [TREE_NODE_KIND.UNGROUPED, 'Ungrouped'],
    ]);
    expect(roots[0].children.map((c) => c.label)).toEqual(['Dev DB']);
    expect(roots[1].children.map((c) => c.label)).toEqual(['Avulsa']);
  });
});
