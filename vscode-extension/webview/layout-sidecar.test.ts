import { describe, expect, it } from 'vitest';
import { SIDECAR } from './constants.js';
import {
  readCollapsedGroups,
  readSidecarDetail,
  readSidecarPositions,
  readSidecarViewport,
  renameDetailKey,
  renameGroupKey,
  withDetail,
  withGroupCollapsed,
  withRawSidecarGroups,
  withViewport,
} from './layout-sidecar.js';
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
    it('lê formato legado (keys/header) e canônico ({ default, tables }), ignorando valores inválidos', () => {
      const legacy = { detail: { a: 'keys', b: 'header', c: 'full', d: 'tudo', e: 3, f: null, 'shop.g': 'keys', tables: 'keys' } };
      expect(readSidecarDetail(legacy)).toEqual({
        default: 'full',
        tables: { a: 'keys_only', b: 'collapsed', 'shop.g': 'keys_only', tables: 'keys_only' },
      });

      const canonical = { detail: { default: 'keys_only', tables: { a: 'full', b: 'collapsed', c: 'keys_only' } } };
      expect(readSidecarDetail(canonical)).toEqual({
        default: 'keys_only',
        tables: { a: 'full', b: 'collapsed' },
      });
    });

    it.each([null, undefined, 3, 'x', [], {}, { detail: 1 }, { detail: [] }, { detail: 'keys' }])('sem detail para %j', (raw) => {
      expect(readSidecarDetail(raw)).toEqual({ default: 'full', tables: {} });
    });

    it('withDetail grava no formato canônico preservando as demais chaves do sidecar', () => {
      const layout = { tables: { a: { x: 1, y: 2 } }, colors: { a: '#fff' }, show_lineage: false, viewport: { zoom: 1, pan_x: 0, pan_y: 0 } };
      const next = withDetail(layout, { default: 'keys_only', tables: { a: 'full', b: 'collapsed' } });
      expect(next).toEqual({ ...layout, detail: { default: 'keys_only', tables: { a: 'full', b: 'collapsed' } } });
      expect(layout).not.toHaveProperty('detail');
    });

    it('withDetail vazio remove a chave e mantém o resto', () => {
      const layout = { tables: {}, detail: { tables: { a: 'keys_only' } } };
      expect(withDetail(layout, { default: 'full', tables: {} })).toEqual({ tables: {} });
      expect(withDetail(null, { default: 'full', tables: {} })).toEqual({});
    });

    it('withDetail não grava overrides redundantes nem valor inválido', () => {
      expect(withDetail({}, { default: 'full', tables: { a: 'full', b: 'lixo', c: 'keys_only' } } as never)).toEqual({
        detail: { tables: { c: 'keys_only' } },
      });
    });

    it('renameDetailKey leva a chave para o novo nome e remove o antigo', () => {
      const layout = { tables: {}, detail: { users: 'keys', posts: 'header' } };
      expect(renameDetailKey(layout, 'users', 'people')).toEqual({
        tables: {},
        detail: { tables: { people: 'keys_only', posts: 'collapsed' } },
      });
    });

    it('renameDetailKey sem entrada para o nome antigo devolve o sidecar igual', () => {
      const layout = { detail: { tables: { posts: 'collapsed' } } };
      expect(renameDetailKey(layout, 'users', 'people')).toEqual(layout);
      expect(renameDetailKey(null, 'users', 'people')).toEqual({});
    });
  });

  describe('groups (grupos recolhidos)', () => {
    it('lê só os grupos com collapsed true', () => {
      const layout = { groups: { core: { color: '#111111', collapsed: true }, off: { collapsed: false }, tinto: { color: '#222222' }, lixo: 3, txt: { collapsed: 'sim' } } };
      expect(readCollapsedGroups(layout)).toEqual(new Set(['core']));
      for (const raw of [null, undefined, 3, [], {}, { groups: 1 }, { groups: [] }]) expect(readCollapsedGroups(raw)).toEqual(new Set());
    });

    it('withGroupCollapsed não grava collapsed false, remove entrada vazia e preserva o resto', () => {
      const layout = { tables: { a: { x: 1, y: 2 } }, groups: { core: { color: '#111111', collapsed: true }, pay: { collapsed: true } } };
      expect(withGroupCollapsed(layout, 'core', false)).toEqual({ tables: layout.tables, groups: { core: { color: '#111111' }, pay: { collapsed: true } } });
      expect(withGroupCollapsed(layout, 'pay', false)).toEqual({ tables: layout.tables, groups: { core: { color: '#111111', collapsed: true } } });
      expect(withGroupCollapsed({ groups: { pay: { collapsed: true } }, tables: {} }, 'pay', false)).toEqual({ tables: {} });
      expect(withGroupCollapsed(null, 'novo', true)).toEqual({ groups: { novo: { collapsed: true } } });
      expect(withGroupCollapsed(null, 'novo', false)).toEqual({});
      expect(layout.groups.core.collapsed).toBe(true);
    });

    it('renameGroupKey leva collapsed e cor para o novo nome', () => {
      const layout = { groups: { core: { color: '#111111', collapsed: true }, outro: { collapsed: true } } };
      expect(renameGroupKey(layout, 'core', 'novo')).toEqual({ groups: { novo: { color: '#111111', collapsed: true }, outro: { collapsed: true } } });
      expect(renameGroupKey(layout, 'ghost', 'x')).toBe(layout);
      expect(renameGroupKey(layout, 'core', 'core')).toBe(layout);
      expect(renameGroupKey(null, 'a', 'b')).toEqual({});
    });

    it('withRawSidecarGroups aplica os grupos da sala e remove a chave quando vazios', () => {
      const layout = { tables: {}, groups: { velho: { collapsed: true } } };
      expect(withRawSidecarGroups(layout, { core: { color: '#111111', collapsed: true }, off: { collapsed: false }, lixo: 1 })).toEqual({
        tables: {},
        groups: { core: { color: '#111111', collapsed: true } },
      });
      expect(withRawSidecarGroups(layout, {})).toEqual({ tables: {} });
    });
  });
});
