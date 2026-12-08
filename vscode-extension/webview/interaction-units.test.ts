import { describe, expect, it } from 'vitest';
import { ACTION_ID, isActionId } from '../shared/protocol.js';
import { ACTION_SPECS, ActionRegistry } from './actions.js';
import { DIRECTION, NODE_KIND } from './constants.js';
import { neighborhood } from './focus-mode.js';
import { KEY_BINDINGS } from './keyboard.js';
import { withPositions } from './layout-sidecar.js';
import { nextNode, type NavNode } from './navigation.js';
import { edgeSelectionName, findEdgeByName } from './outline.js';
import type { EdgeModel, SceneModel } from './scene-model.js';

const node = (id: string, x: number, y: number, kind: NavNode['kind'] = NODE_KIND.TABLE): NavNode => ({ kind, id, x, y, w: 100, h: 50 });

describe('navegação por setas', () => {
  const nodes = [node('a', 0, 0), node('b', 300, 0), node('c', 0, 200), node('far', 900, 10)];

  it('escolhe o vizinho mais próximo na direção da seta', () => {
    expect(nextNode(nodes, { kind: NODE_KIND.TABLE, id: 'a' }, DIRECTION.RIGHT)?.id).toBe('b');
    expect(nextNode(nodes, { kind: NODE_KIND.TABLE, id: 'a' }, DIRECTION.DOWN)?.id).toBe('c');
    expect(nextNode(nodes, { kind: NODE_KIND.TABLE, id: 'b' }, DIRECTION.LEFT)?.id).toBe('a');
  });

  it('sem vizinho na direção, fica onde está (undefined)', () => {
    expect(nextNode(nodes, { kind: NODE_KIND.TABLE, id: 'a' }, DIRECTION.UP)).toBeUndefined();
  });

  it('sem origem, começa pelo primeiro', () => {
    expect(nextNode(nodes, undefined, DIRECTION.RIGHT)?.id).toBe('a');
  });

  it('prefere o cartão em linha reta ao mais próximo em diagonal', () => {
    const list = [node('o', 0, 0), node('diag', 120, 400), node('reto', 600, 0)];
    expect(nextNode(list, { kind: NODE_KIND.TABLE, id: 'o' }, DIRECTION.RIGHT)?.id).toBe('reto');
  });
});

const edge = (from: string, to: string): EdgeModel =>
  ({ id: `${from}->${to}`, fromTable: from, toTable: to, fromCol: 'x', toCol: 'id', refLabel: `${from}.x → ${to}.id` }) as EdgeModel;

describe('vizinhança do modo foco', () => {
  const model = { edges: [edge('a', 'b'), edge('b', 'c'), edge('c', 'd')] } as unknown as SceneModel;

  it('0 saltos é só a semente; 1 e 2 saltos andam nas duas direções da relação', () => {
    expect([...neighborhood(model, ['b'], 0)]).toEqual(['b']);
    expect([...neighborhood(model, ['b'], 1)].sort()).toEqual(['a', 'b', 'c']);
    expect([...neighborhood(model, ['b'], 2)].sort()).toEqual(['a', 'b', 'c', 'd']);
  });
});

describe('seleção de relação', () => {
  const outline = {
    groups: [],
    tables: [],
    enums: [],
    refs: [{ name: 'fk_pedido', from: { table: 'a', columns: ['x'] }, to: { table: 'b', columns: ['id'] }, relation: '>' }],
  };
  const edges = [edge('a', 'b'), edge('c', 'd')];

  it('publica o nome declarado da ref, ou o rótulo quando ela não tem nome', () => {
    expect(edgeSelectionName(edges[0], outline)).toBe('fk_pedido');
    expect(edgeSelectionName(edges[1], outline)).toBe('c.x → d.id');
    expect(edgeSelectionName(edges[1], undefined)).toBe('c.x → d.id');
  });

  it('reveal acha a aresta pelo rótulo ou pelo nome declarado', () => {
    expect(findEdgeByName('c.x → d.id', edges, outline)).toBe(edges[1]);
    expect(findEdgeByName('fk_pedido', edges, outline)).toBe(edges[0]);
    expect(findEdgeByName('nada', edges, outline)).toBeUndefined();
  });
});

describe('sidecar de posições', () => {
  it('troca só x/y, preserva o resto da entrada e as outras chaves do arquivo', () => {
    const layout = { tables: { users: { x: 1, y: 2, color: '#fff' }, other: { x: 9, y: 9 } }, viewport: { zoom: 1 }, colors: { users: '#000' } };
    const next = withPositions(layout, { users: { x: 10.4, y: 20.6 }, fresh: { x: 5, y: 6 } });
    expect(next).toEqual({
      tables: { users: { x: 10, y: 21, color: '#fff' }, other: { x: 9, y: 9 }, fresh: { x: 5, y: 6 } },
      viewport: { zoom: 1 },
      colors: { users: '#000' },
    });
    expect(layout.tables.users).toEqual({ x: 1, y: 2, color: '#fff' });
  });

  it('aceita sidecar nulo', () => {
    expect(withPositions(null, { a: { x: 1, y: 2 } })).toEqual({ tables: { a: { x: 1, y: 2 } } });
  });
});

describe('registro e atalhos', () => {
  it('cada ActionId tem exatamente uma descrição', () => {
    for (const id of Object.values(ACTION_ID)) expect(ACTION_SPECS.filter((s) => s.id === id)).toHaveLength(1);
  });

  it('run devolve false para id desconhecido e não chama nada', () => {
    const handlers = Object.fromEntries(Object.values(ACTION_ID).map((id) => [id, () => calls.push(id)])) as never;
    const calls: string[] = [];
    const registry = new ActionRegistry(handlers);
    expect(registry.run('NaoExiste')).toBe(false);
    expect(registry.run(ACTION_ID.RELAYOUT)).toBe(true);
    expect(calls).toEqual([ACTION_ID.RELAYOUT]);
    expect(isActionId('Relayout')).toBe(true);
    expect(isActionId('relayout')).toBe(false);
  });

  it('nenhum atalho de canvas usa Ctrl+K, B, E, T ou N', () => {
    const forbidden = ['k', 'b', 'e', 't', 'n'];
    for (const b of KEY_BINDINGS.filter((x) => x.ctrl)) expect(forbidden).not.toContain(b.key);
  });
});
