import { describe, expect, it } from 'vitest';
import { SIDECAR } from './constants.js';
import { readSidecarPositions, readSidecarViewport, withViewport } from './layout-sidecar.js';
import { Viewport } from './viewport.js';

describe('layout-sidecar', () => {
  it('lê posições de `tables`, ignorando entradas inválidas', () => {
    const layout = {
      [SIDECAR.TABLES]: { users: { x: 1, y: 2 }, bad: { x: 'a', y: 2 }, nan: { x: NaN, y: 0 }, nul: null, 'enum:status': { x: 5, y: 6 } },
    };
    expect(readSidecarPositions(layout)).toEqual({ users: { x: 1, y: 2 }, 'enum:status': { x: 5, y: 6 } });
  });

  it.each([null, undefined, 3, 'x', [], {}, { tables: 1 }, { tables: [] }])('sem posições para %j', (raw) => {
    expect(readSidecarPositions(raw)).toEqual({});
  });

  it('lê o viewport salvo', () => {
    const vp = readSidecarViewport({ viewport: { zoom: 0.5, pan_x: 3, pan_y: 4 } });
    expect(vp).toMatchObject({ zoom: 0.5, panX: 3, panY: 4 });
    expect(readSidecarViewport({})).toBeUndefined();
    expect(readSidecarViewport(null)).toBeUndefined();
  });

  it('withViewport preserva as demais chaves do sidecar', () => {
    const layout = { version: 1, tables: { a: { x: 1, y: 1 } }, colors: { a: '#fff' }, edges: {}, viewport: { zoom: 1, pan_x: 0, pan_y: 0 } };
    const next = withViewport(layout, new Viewport({ zoom: 2, panX: 5, panY: 6 }));
    expect(next).toEqual({ ...layout, viewport: { zoom: 2, pan_x: 5, pan_y: 6 } });
    expect(layout.viewport.zoom).toBe(1);
  });

  it('withViewport cria o sidecar quando não existia', () => {
    expect(withViewport(null, new Viewport({ zoom: 1, panX: 1, panY: 2 }))).toEqual({ viewport: { zoom: 1, pan_x: 1, pan_y: 2 } });
  });
});
