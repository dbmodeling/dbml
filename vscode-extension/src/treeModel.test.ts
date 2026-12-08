import { describe, expect, it } from 'vitest';
import { ELEMENT_KIND, type DiagramOutline } from '../shared/protocol.js';
import { TREE_NODE_KIND } from './constants.js';
import { buildRelationshipsModel, buildSchemaModel } from './treeModel.js';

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
      ['orders', '3'],
      ['invoices', '1'],
    ]);
    expect(roots[2].description).toBe('2');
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
