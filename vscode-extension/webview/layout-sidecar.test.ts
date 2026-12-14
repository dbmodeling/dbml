import { describe, expect, it } from 'vitest';
import { SIDECAR } from './constants.js';
import { readSidecarDetail, readSidecarPositions, readSidecarViewport, renameDetailKey, withDetail, withViewport } from './layout-sidecar.js';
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

  describe('detail (nível de detalhe do cartão)', () => {
    it('lê só keys e header; full, valores inválidos e entradas que não são texto são ignorados', () => {
      const layout = { detail: { a: 'keys', b: 'header', c: 'full', d: 'tudo', e: 3, f: null, 'shop.g': 'keys' } };
      expect(readSidecarDetail(layout)).toEqual({ a: 'keys', b: 'header', 'shop.g': 'keys' });
    });

    it.each([null, undefined, 3, 'x', [], {}, { detail: 1 }, { detail: [] }, { detail: 'keys' }])('sem detail para %j', (raw) => {
      expect(readSidecarDetail(raw)).toEqual({});
    });

    it('withDetail grava preservando as demais chaves do sidecar', () => {
      const layout = { tables: { a: { x: 1, y: 2 } }, colors: { a: '#fff' }, show_lineage: false, viewport: { zoom: 1, pan_x: 0, pan_y: 0 } };
      const next = withDetail(layout, { a: 'keys', b: 'header' });
      expect(next).toEqual({ ...layout, detail: { a: 'keys', b: 'header' } });
      expect(layout).not.toHaveProperty('detail');
    });

    it('withDetail com objeto vazio remove a chave e mantém o resto', () => {
      const layout = { tables: {}, detail: { a: 'keys' } };
      expect(withDetail(layout, {})).toEqual({ tables: {} });
      expect(withDetail(null, {})).toEqual({});
    });

    it('withDetail não grava full nem valor inválido', () => {
      expect(withDetail({}, { a: 'full', b: 'lixo', c: 'keys' } as never)).toEqual({ detail: { c: 'keys' } });
    });

    it('renameDetailKey leva a chave para o novo nome e remove o antigo', () => {
      const layout = { tables: {}, detail: { users: 'keys', posts: 'header' } };
      expect(renameDetailKey(layout, 'users', 'people')).toEqual({ tables: {}, detail: { people: 'keys', posts: 'header' } });
    });

    it('renameDetailKey sem entrada para o nome antigo devolve o sidecar igual', () => {
      const layout = { detail: { posts: 'header' } };
      expect(renameDetailKey(layout, 'users', 'people')).toEqual(layout);
      expect(renameDetailKey(null, 'users', 'people')).toEqual({});
    });
  });
});
