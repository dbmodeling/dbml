import { describe, expect, it } from 'vitest';
import { VIEW } from './constants.js';
import { Viewport, rectsIntersect, unionRects } from './viewport.js';

const SIZE = { w: 1000, h: 600 };

describe('Viewport', () => {
  it('converte mundo <-> tela com pan e zoom', () => {
    const v = new Viewport({ zoom: 2, panX: 10, panY: 20 });
    expect(v.worldToScreen({ x: 5, y: 5 })).toEqual({ x: 20, y: 30 });
    expect(v.screenToWorld({ x: 20, y: 30 })).toEqual({ x: 5, y: 5 });
  });

  it('panBy desloca em px de tela', () => {
    const v = new Viewport();
    v.panBy(7, -3);
    expect(v).toMatchObject({ panX: 7, panY: -3 });
  });

  it('zoomAt mantém o ponto sob o cursor fixo no mundo', () => {
    const v = new Viewport({ zoom: 1, panX: 40, panY: 60 });
    const cursor = { x: 300, y: 200 };
    const before = v.screenToWorld(cursor);
    v.zoomAt(cursor, 1.5);
    const after = v.screenToWorld(cursor);
    expect(v.zoom).toBeCloseTo(1.5);
    expect(after.x).toBeCloseTo(before.x);
    expect(after.y).toBeCloseTo(before.y);
  });

  it('zoom respeita os limites', () => {
    const v = new Viewport();
    v.zoomAt({ x: 0, y: 0 }, 1000);
    expect(v.zoom).toBe(VIEW.ZOOM_MAX);
    v.zoomAt({ x: 0, y: 0 }, 1 / 1000);
    expect(v.zoom).toBe(VIEW.ZOOM_MIN);
  });

  it('fit enquadra os limites com margem e centraliza', () => {
    const v = new Viewport();
    const bounds = { x: 100, y: 50, w: 2000, h: 1000 };
    v.fit(bounds, SIZE);
    const tl = v.worldToScreen({ x: bounds.x, y: bounds.y });
    const br = v.worldToScreen({ x: bounds.x + bounds.w, y: bounds.y + bounds.h });
    expect(tl.x).toBeGreaterThanOrEqual(VIEW.FIT_PADDING_PX - 1e-6);
    expect(tl.y).toBeGreaterThanOrEqual(VIEW.FIT_PADDING_PX - 1e-6);
    expect(br.x).toBeLessThanOrEqual(SIZE.w - VIEW.FIT_PADDING_PX + 1e-6);
    expect(br.y).toBeLessThanOrEqual(SIZE.h - VIEW.FIT_PADDING_PX + 1e-6);
    // centralizado: sobras iguais dos dois lados
    expect(tl.x).toBeCloseTo(SIZE.w - br.x);
    expect(tl.y).toBeCloseTo(SIZE.h - br.y);
  });

  it('fit não amplia diagramas pequenos além de FIT_MAX_ZOOM', () => {
    const v = new Viewport();
    v.fit({ x: 0, y: 0, w: 10, h: 10 }, SIZE);
    expect(v.zoom).toBe(VIEW.FIT_MAX_ZOOM);
  });

  it('fit sem conteúdo volta para zoom 1 na origem', () => {
    const v = new Viewport({ zoom: 0.4, panX: 9, panY: 9 });
    v.fit(undefined, SIZE);
    expect(v).toMatchObject({ zoom: 1, panX: 0, panY: 0 });
  });

  it('visibleRect devolve a janela em coordenadas de mundo, com margem de tela', () => {
    const v = new Viewport({ zoom: 2, panX: 100, panY: 0 });
    expect(v.visibleRect(SIZE, 0)).toEqual({ x: -50, y: 0, w: 500, h: 300 });
    expect(v.visibleRect(SIZE, 20)).toEqual({ x: -60, y: -10, w: 520, h: 320 });
  });

  it('cssTransform usa translate+scale', () => {
    expect(new Viewport({ zoom: 0.5, panX: 3, panY: 4 }).cssTransform()).toBe('translate(3px, 4px) scale(0.5)');
  });

  it('serializa e restaura como no sidecar (zoom, pan_x, pan_y)', () => {
    const v = new Viewport({ zoom: 0.5, panX: 3, panY: 4 });
    expect(v.toLayout()).toEqual({ zoom: 0.5, pan_x: 3, pan_y: 4 });
    expect(Viewport.fromLayout({ zoom: 0.5, pan_x: 3, pan_y: 4 })).toMatchObject({ zoom: 0.5, panX: 3, panY: 4 });
  });

  it.each([null, undefined, 1, {}, { zoom: 'a', pan_x: 0, pan_y: 0 }, { zoom: 1, pan_x: NaN, pan_y: 0 }, { zoom: 0, pan_x: 0, pan_y: 0 }])(
    'fromLayout rejeita %j',
    (raw) => {
      expect(Viewport.fromLayout(raw)).toBeUndefined();
    }
  );

  it('fromLayout prende o zoom aos limites', () => {
    expect(Viewport.fromLayout({ zoom: 99, pan_x: 0, pan_y: 0 })?.zoom).toBe(VIEW.ZOOM_MAX);
  });
});

describe('rects', () => {
  it('rectsIntersect inclui bordas que se tocam', () => {
    const a = { x: 0, y: 0, w: 10, h: 10 };
    expect(rectsIntersect(a, { x: 10, y: 0, w: 5, h: 5 })).toBe(true);
    expect(rectsIntersect(a, { x: 11, y: 0, w: 5, h: 5 })).toBe(false);
    expect(rectsIntersect(a, { x: 0, y: -6, w: 5, h: 5 })).toBe(false);
  });

  it('unionRects', () => {
    expect(unionRects([{ x: 0, y: 0, w: 10, h: 10 }, { x: 20, y: 5, w: 10, h: 10 }])).toEqual({ x: 0, y: 0, w: 30, h: 15 });
    expect(unionRects([])).toBeUndefined();
  });
});
