import { describe, expect, it, vi } from 'vitest';
import { CLS, EVENT, VIEW } from './constants.js';
import { DiagramView } from './diagram-view.js';
import { buildSceneModel, type SceneModel } from './scene-model.js';
import type { LayoutMetrics } from './scene-types.js';
import { FakeDocument, type FakeElement } from './test/fakeDom.js';
import { Viewport } from './viewport.js';

const METRICS = { card_w: 260, header_h: 44, row_h: 30, group_pad: 32, card_footer_h: 8, row_top_offset: 4 } as LayoutMetrics;

function model(tables: Array<[string, number, number]>): SceneModel {
  return buildSceneModel({
    analysis: { diagnostics: [], schema: { tables: tables.map(([name]) => ({ name, columns: [] })), groups: [] } },
    scene: {
      positions: {},
      tables: tables.map(([name, x, y]) => ({ name, x, y, w: 260, h: 52, tint: null, group: null, fk_columns: [] })),
      groups: [],
      edges: [],
    },
    metrics: METRICS,
    palette: ['#111111'],
  });
}

function setup(size = { w: 1000, h: 600 }) {
  const doc = new FakeDocument();
  const win = doc.createElement('window');
  const onChange = vi.fn();
  const view = new DiagramView(doc as unknown as Document, win as never, size, onChange);
  const svg = view.element as unknown as FakeElement;
  return { view, svg, win, onChange };
}

const world = (svg: FakeElement) => svg.byClass(CLS.WORLD)[0];

describe('DiagramView', () => {
  it('na primeira cena sem viewport salvo ajusta à tela (enquadra todos os cartões)', () => {
    const { view, onChange } = setup();
    view.setScene(model([['a', 0, 0], ['b', 4000, 2000]]), undefined);
    expect(view.viewport.zoom).toBeLessThan(1);
    const tl = view.viewport.worldToScreen({ x: 0, y: 0 });
    const br = view.viewport.worldToScreen({ x: 4260, y: 2052 });
    expect(tl.x).toBeGreaterThanOrEqual(0);
    expect(br.x).toBeLessThanOrEqual(1000);
    expect(br.y).toBeLessThanOrEqual(600);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('com viewport salvo usa-o em vez de ajustar', () => {
    const { view } = setup();
    view.setScene(model([['a', 0, 0], ['b', 4000, 2000]]), new Viewport({ zoom: 2, panX: 11, panY: 12 }));
    expect(view.viewport).toMatchObject({ zoom: 2, panX: 11, panY: 12 });
  });

  it('cenas seguintes preservam o viewport atual', () => {
    const { view } = setup();
    view.setScene(model([['a', 0, 0]]), new Viewport({ zoom: 0.5, panX: 5, panY: 6 }));
    view.setScene(model([['a', 0, 0], ['b', 900, 0]]), undefined);
    expect(view.viewport).toMatchObject({ zoom: 0.5, panX: 5, panY: 6 });
  });

  it('gestos mudam o transform, aplicam culling e avisam o dono', () => {
    const { view, svg, onChange } = setup();
    view.setScene(model([['a', 0, 0], ['b', 6000, 0]]), new Viewport());
    expect(view.renderer.stats.tables.visible).toBe(1);
    svg.dispatch(EVENT.WHEEL, { deltaX: 6000, deltaY: 0, deltaMode: 0 });
    expect(world(svg).style.transform).toContain('-6000px');
    expect(view.renderer.stats.tables).toEqual({ total: 2, visible: 1 });
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange.mock.calls[0][0]).toBe(view.viewport);
  });

  it('fit() reenquadra e avisa', () => {
    const { view, onChange } = setup();
    view.setScene(model([['a', 0, 0], ['b', 4000, 0]]), new Viewport({ zoom: 3 }));
    view.fit();
    expect(view.viewport.zoom).toBeLessThan(1);
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('zoomTo(valor) é fator de escala (1 = 100%) em torno do centro; "fit" ajusta', () => {
    const { view } = setup();
    view.setScene(model([['a', 0, 0], ['b', 4000, 0]]), new Viewport({ zoom: 1, panX: 0, panY: 0 }));
    const center = view.viewport.screenToWorld({ x: 500, y: 300 });
    view.zoomTo(2);
    expect(view.viewport.zoom).toBe(2);
    const after = view.viewport.screenToWorld({ x: 500, y: 300 });
    expect(after.x).toBeCloseTo(center.x);
    expect(after.y).toBeCloseTo(center.y);
    view.zoomTo('fit');
    expect(view.viewport.zoom).toBeLessThan(1);
  });

  it('resize atualiza a janela do culling', () => {
    const { view } = setup({ w: 100, h: 100 });
    view.setScene(model([['a', 0, 0], ['b', 700, 0]]), new Viewport());
    expect(view.renderer.stats.tables.visible).toBe(1);
    view.resize({ w: 2000, h: 600 });
    expect(view.renderer.stats.tables.visible).toBe(2);
  });

  it('o zoom pedido respeita os limites', () => {
    const { view } = setup();
    view.setScene(model([['a', 0, 0]]), new Viewport());
    view.zoomTo(1000);
    expect(view.viewport.zoom).toBe(VIEW.ZOOM_MAX);
  });
});
