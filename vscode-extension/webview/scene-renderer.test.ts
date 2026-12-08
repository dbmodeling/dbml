import { describe, expect, it } from 'vitest';
import { ATTR, CLS, CSS_DISPLAY_NONE, DATA, DRAW, MARK, NODE_KIND, ROLE, TABINDEX_FOCUSABLE } from './constants.js';
import { buildSceneModel, type SceneModel } from './scene-model.js';
import { SceneRenderer } from './scene-renderer.js';
import type { LayoutMetrics, SceneAnalysis, SceneGeometry } from './scene-types.js';
import { DIAGRAM_STYLESHEET, THEME_VARS } from './styles.js';
import { FakeDocument, type FakeElement } from './test/fakeDom.js';
import { Viewport } from './viewport.js';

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
const SIZE = { w: 800, h: 600 };

function sample(): SceneModel {
  const analysis: SceneAnalysis = {
    diagnostics: [],
    schema: {
      tables: [
        {
          name: 'users',
          columns: [
            { name: 'id', ty: 'int', pk: true },
            { name: 'email', ty: 'text', pk: false },
            { name: 'name', ty: 'text', pk: false },
            { name: 'created_at', ty: 'timestamp', pk: false },
          ],
        },
        {
          name: 'orders',
          columns: [
            { name: 'id', ty: 'int', pk: true },
            { name: 'user_id', ty: 'int', pk: false, fk: true },
          ],
        },
        { name: 'far_away', columns: [{ name: 'id', ty: 'int', pk: true }] },
      ],
      groups: [{ name: 'sales', tables: ['orders'], color: '#00aa00' }],
    },
  };
  const scene: SceneGeometry = {
    positions: {},
    tables: [
      { name: 'users', x: 0, y: 0, w: 260, h: 172, tint: '#9e87e0', group: null, fk_columns: [] },
      { name: 'orders', x: 300, y: 0, w: 260, h: 82, tint: null, group: 'sales', fk_columns: ['user_id'] },
      { name: 'far_away', x: 5000, y: 5000, w: 260, h: 82, tint: null, group: null, fk_columns: [] },
    ],
    enums: [{ name: 'status', x: 0, y: 300, w: 260, h: 102, values: ['a', 'b', 'c'] }],
    groups: [{ name: 'sales', x: 268, y: -32, w: 324, h: 146, color: '#00aa00' }],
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
      {
        from_table: 'far_away',
        from_col: 'id',
        to_table: 'users',
        to_col: 'id',
        points: [
          { x: 5000, y: 5000 },
          { x: 5100, y: 5100 },
        ],
        svg_path: 'M 5000 5000 L 5100 5100',
        start_label: '1',
        start_label_pos: { x: 5000, y: 5000 },
        end_label: '1',
        end_label_pos: { x: 5100, y: 5100 },
        cardinality: '1:1',
      },
    ],
  };
  return buildSceneModel({ analysis, scene, metrics: METRICS, palette: ['#589aed', '#00b1ba'] });
}

function setup() {
  const doc = new FakeDocument();
  const renderer = new SceneRenderer(doc as unknown as Document);
  renderer.render(sample());
  const svg = renderer.svg as unknown as FakeElement;
  const card = (name: string) => svg.findAll((e) => e.attrs[DATA.KIND] === NODE_KIND.TABLE && e.attrs[DATA.NAME] === name)[0];
  return { doc, renderer, svg, card };
}

describe('SceneRenderer: estrutura', () => {
  it('cada tabela vira um cartão focável com role e aria-label', () => {
    const { card } = setup();
    const users = card('users');
    expect(users.attrs[ATTR.ROLE]).toBe(ROLE.GROUP);
    expect(users.attrs[ATTR.TABINDEX]).toBe(TABINDEX_FOCUSABLE);
    expect(users.attrs[ATTR.ARIA_LABEL]).toBe('Tabela users, 4 colunas');
    expect(card('orders').attrs[ATTR.ARIA_LABEL]).toBe('Tabela orders, 2 colunas');
  });

  it('posiciona o cartão e desenha cabeçalho com faixa de cor, nome e contagem', () => {
    const { card } = setup();
    const users = card('users');
    expect(users.attrs[ATTR.TRANSFORM]).toBe('translate(0, 0)');
    const stripe = users.byClass(CLS.CARD_STRIPE)[0];
    expect(stripe.attrs[ATTR.FILL]).toBe('#9e87e0');
    expect(stripe.attrs[ATTR.HEIGHT]).toBe(String(DRAW.STRIPE_H));
    expect(users.byClass(CLS.CARD_TITLE)[0].textContent).toBe('users');
    expect(users.byClass(CLS.CARD_COUNT)[0].textContent).toBe('4');
    expect(users.byClass(CLS.CARD_BODY)[0].attrs[ATTR.WIDTH]).toBe('260');
    expect(users.byClass(CLS.CARD_BODY)[0].attrs[ATTR.HEIGHT]).toBe('172');
  });

  it('tabela sem cor usa a cor do grupo e, sem grupo, a paleta', () => {
    const { card } = setup();
    expect(card('orders').byClass(CLS.CARD_STRIPE)[0].attrs[ATTR.FILL]).toBe('#00aa00');
    expect(card('far_away').byClass(CLS.CARD_STRIPE)[0].attrs[ATTR.FILL]).toBe('#589aed');
  });

  it('linhas mostram marcador PK/FK, nome e tipo, abaixo do cabeçalho (métricas do núcleo)', () => {
    const { card } = setup();
    const rows = card('orders').byClass(CLS.ROW);
    expect(rows).toHaveLength(2);
    expect(rows[0].byClass(CLS.ROW_MARK)[0].textContent).toBe(MARK.PK);
    expect(rows[1].byClass(CLS.ROW_MARK)[0].textContent).toBe(MARK.FK);
    expect(rows[1].byClass(CLS.ROW_NAME)[0].textContent).toBe('user_id');
    expect(rows[1].byClass(CLS.ROW_TYPE)[0].textContent).toBe('int');
    expect(rows[0].attrs[ATTR.TRANSFORM]).toBe(`translate(0, ${METRICS.header_h + METRICS.row_top_offset})`);
    expect(rows[1].attrs[ATTR.TRANSFORM]).toBe(`translate(0, ${METRICS.header_h + METRICS.row_top_offset + METRICS.row_h})`);
  });

  it('coluna comum fica sem marcador', () => {
    const { card } = setup();
    expect(card('users').byClass(CLS.ROW)[1].byClass(CLS.ROW_MARK)[0].textContent).toBe('');
  });

  it('grupo: fundo tingido a ~7%, borda tracejada na cor do grupo e rótulo', () => {
    const { svg } = setup();
    const region = svg.byClass(CLS.GROUP)[0];
    const box = region.byClass(CLS.GROUP_BOX)[0];
    expect(box.attrs[ATTR.FILL]).toBe('#00aa00');
    expect(box.attrs[ATTR.FILL_OPACITY]).toBe(String(DRAW.GROUP_FILL_OPACITY));
    expect(DRAW.GROUP_FILL_OPACITY).toBeCloseTo(0.07);
    expect(box.attrs[ATTR.STROKE]).toBe('#00aa00');
    expect(DIAGRAM_STYLESHEET).toContain(`stroke-dasharray: ${DRAW.GROUP_DASH}`);
    expect(region.byClass(CLS.GROUP_LABEL)[0].textContent).toBe('sales');
  });

  it('enum: cartão focável com valores', () => {
    const { svg } = setup();
    const en = svg.findAll((e) => e.attrs[DATA.KIND] === NODE_KIND.ENUM)[0];
    expect(en.attrs[ATTR.ARIA_LABEL]).toBe('Enum status, 3 valores');
    expect(en.attrs[ATTR.TABINDEX]).toBe(TABINDEX_FOCUSABLE);
    expect(en.byClass(CLS.ROW).map((r) => r.byClass(CLS.ROW_NAME)[0].textContent)).toEqual(['a', 'b', 'c']);
  });

  it('arestas usam o svg_path do núcleo e rótulos de cardinalidade', () => {
    const { svg } = setup();
    const edge = svg.byClass(CLS.EDGE)[0];
    expect(edge.findAll((e) => e.tag === 'path')[0].attrs[ATTR.D]).toBe('M 300 98 L 260 68');
    expect(edge.byClass(CLS.EDGE_LABEL).map((t) => t.textContent)).toEqual(['N', '1']);
    expect(edge.attrs[ATTR.ARIA_LABEL]).toBe('Relação orders.user_id para users.id, N:1');
  });

  it('o svg é nomeado e traz o stylesheet embutido', () => {
    const { svg } = setup();
    expect(svg.attrs[ATTR.ARIA_LABEL]).toBe('Diagrama de banco de dados');
    expect(svg.findAll((e) => e.tag === 'style')[0].textContent).toBe(DIAGRAM_STYLESHEET);
  });

  it('elementFor localiza cartões por tipo e nome', () => {
    const { renderer, card } = setup();
    expect(renderer.elementFor(NODE_KIND.TABLE, 'users')).toBe(card('users'));
    expect(renderer.elementFor(NODE_KIND.TABLE, 'nada')).toBeUndefined();
  });
});

describe('tema: só variáveis --dbm-* (ticket 05 as liga às --vscode-*)', () => {
  it('o stylesheet não tem cor literal nem --vscode-*', () => {
    expect(DIAGRAM_STYLESHEET).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(DIAGRAM_STYLESHEET).not.toMatch(/rgba?\(|hsla?\(/);
    expect(DIAGRAM_STYLESHEET).not.toContain('--vscode-');
  });

  it('usa apenas as variáveis do contrato', () => {
    const used = new Set([...DIAGRAM_STYLESHEET.matchAll(/var\((--[a-z-]+)\)/g)].map((m) => m[1]));
    for (const name of used) expect(THEME_VARS as readonly string[]).toContain(name);
    expect(used.size).toBeGreaterThan(0);
  });

  it('o contrato de variáveis é o combinado com o ticket 05', () => {
    expect([...THEME_VARS].sort()).toEqual(
      [
        '--dbm-canvas-bg',
        '--dbm-grid',
        '--dbm-card-bg',
        '--dbm-card-border',
        '--dbm-fg',
        '--dbm-fg-muted',
        '--dbm-focus',
        '--dbm-selection-bg',
        '--dbm-edge',
        '--dbm-error',
        '--dbm-font-ui',
        '--dbm-font-code',
        '--dbm-pk-icon',
        '--dbm-widget-shadow',
      ].sort()
    );
  });
});

describe('SceneRenderer: viewport e culling', () => {
  it('aplica pan/zoom como transform CSS no grupo raiz', () => {
    const { renderer, svg } = setup();
    renderer.applyViewport(new Viewport({ zoom: 0.5, panX: 10, panY: 20 }), SIZE);
    expect(svg.byClass(CLS.WORLD)[0].style.transform).toBe('translate(10px, 20px) scale(0.5)');
  });

  it('esconde cartões e arestas fora da vista e mostra os visíveis', () => {
    const { renderer, card, svg } = setup();
    renderer.applyViewport(new Viewport(), SIZE);
    expect(card('users').style.display).not.toBe(CSS_DISPLAY_NONE);
    expect(card('far_away').style.display).toBe(CSS_DISPLAY_NONE);
    const [near, far] = svg.byClass(CLS.EDGE);
    expect(near.style.display).not.toBe(CSS_DISPLAY_NONE);
    expect(far.style.display).toBe(CSS_DISPLAY_NONE);
    expect(renderer.stats).toEqual({ tables: { total: 3, visible: 2 }, enums: { total: 1, visible: 1 }, edges: { total: 2, visible: 1 }, groups: { total: 1, visible: 1 } });
  });

  it('pan revela o que estava fora e esconde o que saiu', () => {
    const { renderer, card } = setup();
    renderer.applyViewport(new Viewport(), SIZE);
    renderer.applyViewport(new Viewport({ panX: -5000, panY: -5000 }), SIZE);
    expect(card('far_away').style.display).not.toBe(CSS_DISPLAY_NONE);
    expect(card('users').style.display).toBe(CSS_DISPLAY_NONE);
  });

  it('só toca no DOM de quem mudou de estado (pan barato)', () => {
    const { renderer, card } = setup();
    renderer.applyViewport(new Viewport(), SIZE);
    const users = card('users');
    let writes = 0;
    const style = users.style;
    Object.defineProperty(users, 'style', {
      value: new Proxy(style, {
        set(target, key, value) {
          writes++;
          (target as Record<string, string>)[key as string] = value as string;
          return true;
        },
      }),
    });
    renderer.applyViewport(new Viewport({ panX: -1, panY: -1 }), SIZE);
    expect(writes).toBe(0);
  });

  it('a grade acompanha o pan e o zoom', () => {
    const { renderer, svg } = setup();
    renderer.applyViewport(new Viewport({ zoom: 2, panX: 7, panY: 9 }), SIZE);
    const pattern = svg.findAll((e) => e.tag === 'pattern')[0];
    expect(pattern.attrs[ATTR.X]).toBe('7');
    expect(pattern.attrs[ATTR.Y]).toBe('9');
    expect(pattern.attrs[ATTR.WIDTH]).toBe(String(DRAW.GRID_SIZE * 2));
  });

  it('novo render mantém o foco do cartão que o tinha e reaplica o culling', () => {
    const { renderer, doc, card } = setup();
    renderer.applyViewport(new Viewport(), SIZE);
    card('users').focus();
    expect(doc.activeElement).toBe(card('users'));
    renderer.render(sample());
    expect(doc.activeElement).toBe(card('users'));
    expect(card('far_away').style.display).toBe(CSS_DISPLAY_NONE);
  });
});
