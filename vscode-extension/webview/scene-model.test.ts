import { describe, expect, it } from 'vitest';
import { buildSceneModel, columnAnchorY, columnsLabel, enumLabel, hiddenColumnsLabel, tableLabel } from './scene-model.js';
import type { LayoutMetrics, SceneAnalysis, SceneGeometry } from './scene-types.js';

const METRICS: LayoutMetrics = {
  card_w: 260,
  header_h: 44,
  row_h: 30,
  group_pad: 32,
  card_footer_h: 8,
  row_top_offset: 4,
  enum_columns: 4,
  enum_gap_x: 48,
  enum_base_gap: 72,
  route_gap: 24,
  corner_radius: 8,
};
const PALETTE = ['#111111', '#222222', '#333333'];

const analysis: SceneAnalysis = {
  diagnostics: [],
  schema: {
    tables: [
      { name: 'users', columns: [{ name: 'id', ty: 'int', pk: true }, { name: 'email', ty: 'text', pk: false }] },
      { name: 'orders', color: '#aa0000', columns: [{ name: 'id', ty: 'int', pk: true }, { name: 'user_id', ty: 'int', pk: false, fk: true }] },
      { name: 'items', schema: 'shop', columns: [{ name: 'id', ty: 'int', pk: true }] },
    ],
    groups: [{ name: 'sales', tables: ['orders'], color: '#00aa00' }],
  },
};

const scene: SceneGeometry = {
  positions: {},
  tables: [
    { name: 'users', x: 0, y: 0, w: 260, h: 72, tint: null, group: null, fk_columns: [] },
    { name: 'orders', x: 300, y: 0, w: 260, h: 72, tint: '#aa0000', group: 'sales', fk_columns: ['user_id'] },
    { name: 'shop.items', x: 0, y: 200, w: 260, h: 42, tint: null, group: null, fk_columns: [] },
  ],
  enums: [{ name: 'status', x: 0, y: 400, w: 260, h: 102, values: ['a', 'b', 'c'] }],
  groups: [{ name: 'sales', x: 268, y: -32, w: 324, h: 136, color: '#00aa00' }],
  edges: [
    {
      from_table: 'orders',
      from_col: 'user_id',
      to_table: 'users',
      to_col: 'id',
      points: [
        { x: 300, y: 98 },
        { x: 260, y: 68 },
      ],
      svg_path: 'M 300 98 L 260 68',
      start_label: 'N',
      start_label_pos: { x: 290, y: 90 },
      end_label: '1',
      end_label_pos: { x: 270, y: 60 },
      cardinality: 'N:1',
    },
  ],
};

const model = () => buildSceneModel({ analysis, scene, metrics: METRICS, palette: PALETTE });

describe('rótulos de acessibilidade', () => {
  it('pluraliza colunas e valores', () => {
    expect(columnsLabel(1)).toBe('1 coluna');
    expect(columnsLabel(4)).toBe('4 colunas');
    expect(tableLabel('users', 4)).toBe('Tabela users, 4 colunas');
    expect(enumLabel('status', 3)).toBe('Enum status, 3 valores');
  });
});

describe('buildSceneModel', () => {
  it('liga cada cartão às colunas do esquema, com marcadores PK/FK', () => {
    const { tables } = model();
    const orders = tables.find((t) => t.id === 'orders')!;
    expect(orders.rows).toEqual([
      { name: 'id', type: 'int', pk: true, fk: false },
      { name: 'user_id', type: 'int', pk: false, fk: true },
    ]);
    expect(orders.label).toBe('Tabela orders, 2 colunas');
    expect(orders.count).toBe(2);
  });

  it('resolve a cor do cabeçalho: tint, depois grupo, depois paleta', () => {
    const { tables } = model();
    expect(tables.find((t) => t.id === 'orders')!.color).toBe('#aa0000');
    expect(tables.find((t) => t.id === 'users')!.color).toBe(PALETTE[0]);
    expect(tables.find((t) => t.id === 'shop.items')!.color).toBe(PALETTE[2]);
  });

  it('usa a cor do grupo quando a tabela não tem tint', () => {
    const m = buildSceneModel({
      analysis,
      scene: { ...scene, tables: scene.tables.map((t) => (t.name === 'orders' ? { ...t, tint: null } : t)) },
      metrics: METRICS,
      palette: PALETTE,
    });
    expect(m.tables.find((t) => t.id === 'orders')!.color).toBe('#00aa00');
  });

  it('casa tabelas com schema pelo nome qualificado', () => {
    const items = model().tables.find((t) => t.id === 'shop.items')!;
    expect(items.rows).toHaveLength(1);
    expect(items.name).toBe('shop.items');
  });

  it('tabela sem esquema correspondente fica com zero linhas, sem quebrar', () => {
    const m = buildSceneModel({
      analysis: { ...analysis, schema: { tables: [], groups: [] } },
      scene,
      metrics: METRICS,
      palette: PALETTE,
    });
    expect(m.tables.every((t) => t.rows.length === 0)).toBe(true);
  });

  it('enums, grupos e arestas viram nós com limites', () => {
    const m = model();
    expect(m.enums).toEqual([
      { id: 'status', x: 0, y: 400, w: 260, h: 102, values: ['a', 'b', 'c'], label: 'Enum status, 3 valores' },
    ]);
    expect(m.groups[0]).toMatchObject({ id: 'sales', color: '#00aa00', label: 'Grupo sales' });
    expect(m.edges[0]).toMatchObject({
      id: 'orders.user_id->users.id',
      path: 'M 300 98 L 260 68',
      bounds: { x: 260, y: 68, w: 40, h: 30 },
      label: 'Relação orders.user_id para users.id, N:1',
    });
  });

  it('bounds cobre grupos, cartões e enums', () => {
    expect(model().bounds).toEqual({ x: 0, y: -32, w: 592, h: 534 });
  });

  it('cena vazia tem bounds indefinido', () => {
    const m = buildSceneModel({
      analysis: { diagnostics: [], schema: { tables: [], groups: [] } },
      scene: { positions: {}, tables: [], groups: [], edges: [] },
      metrics: METRICS,
      palette: PALETTE,
    });
    expect(m.bounds).toBeUndefined();
  });

  it('posições das linhas seguem as métricas do núcleo', () => {
    const m = model();
    expect(m.rowTop).toBe(METRICS.header_h + METRICS.row_top_offset);
    expect(m.metrics).toBe(METRICS);
  });

  it('âncora da coluna fica no meio da linha, abaixo do cabeçalho', () => {
    expect(columnAnchorY(METRICS, 0)).toBe(METRICS.header_h + METRICS.row_top_offset + METRICS.row_h / 2);
    expect(columnAnchorY(METRICS, 2)).toBe(columnAnchorY(METRICS, 0) + 2 * METRICS.row_h);
  });
});

describe('nível de detalhe do cartão', () => {
  const collapsed = (hidden: string[], h: number) =>
    buildSceneModel({
      analysis,
      scene: { ...scene, tables: scene.tables.map((t) => (t.name === 'orders' ? { ...t, h, hidden_columns: hidden } : t)) },
      metrics: METRICS,
      palette: PALETTE,
    }).tables.find((t) => t.id === 'orders')!;

  it('só desenha as colunas visíveis, mantém o contador com o total e usa a altura visível da cena', () => {
    const orders = collapsed(['user_id'], 42);
    expect(orders.rows.map((r) => r.name)).toEqual(['id']);
    expect(orders.count).toBe(2);
    expect(orders.hidden).toBe(1);
    expect(orders.h).toBe(42);
  });

  it('cartão só com o cabeçalho esconde todas as linhas', () => {
    const orders = collapsed(['id', 'user_id'], 44);
    expect(orders.rows).toEqual([]);
    expect(orders.hidden).toBe(2);
  });

  it('o rótulo diz quantas colunas o cartão recolhido esconde', () => {
    expect(hiddenColumnsLabel(12)).toBe('+12 colunas');
    expect(hiddenColumnsLabel(1)).toBe('+1 coluna');
    expect(collapsed(['user_id'], 42).label).toBe('Tabela orders, 2 colunas, +1 coluna');
    expect(tableLabel('t', 14, 12)).toBe('Tabela t, 14 colunas, +12 colunas');
  });

  it('cartão completo não muda: sem hidden_columns, hidden é 0 e o rótulo é o de sempre', () => {
    const orders = model().tables.find((t) => t.id === 'orders')!;
    expect(orders.hidden).toBe(0);
    expect(orders.label).toBe('Tabela orders, 2 colunas');
  });
});
