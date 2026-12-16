import { describe, expect, it } from 'vitest';
import { diffStyle, mergeSnapshotIntoSidecar, movedPositions, sidecarToSnapshot } from './layoutSync.js';

describe('layoutSync (sidecar ↔ layout_tables/layout_groups)', () => {
  it('lê posições, cores e grupos do sidecar e descarta coordenadas não finitas', () => {
    const snap = sidecarToSnapshot({
      tables: { users: { x: 10, y: 20, extra: 1 }, bad: { x: 'a', y: 2 }, inf: { x: Infinity, y: 0 } },
      colors: { users: '#ff0000', nope: 3 },
      groups: { core: { color: '#00ff00', collapsed: true } },
      viewport: { zoom: 1, pan_x: 0, pan_y: 0 },
    });
    expect(snap).toEqual({
      tables: { users: { x: 10, y: 20 } },
      colors: { users: '#ff0000' },
      groups: { core: { color: '#00ff00', collapsed: true } },
    });
    expect(sidecarToSnapshot(null)).toEqual({ tables: {}, colors: {}, groups: {} });
  });

  it('remoto → sidecar: troca só x/y, preserva o resto (viewport, campos extras, tabelas ausentes)', () => {
    const merged = mergeSnapshotIntoSidecar(
      { tables: { users: { x: 0, y: 0, keep: true }, posts: { x: 5, y: 5 } }, viewport: { zoom: 2, pan_x: 1, pan_y: 1 } },
      { tables: { users: { x: 100, y: 200 } }, colors: { users: '#123456' }, groups: {} }
    );
    expect(merged).toEqual({
      tables: { users: { x: 100, y: 200, keep: true }, posts: { x: 5, y: 5 } },
      colors: { users: '#123456' },
      viewport: { zoom: 2, pan_x: 1, pan_y: 1 },
    });
  });

  it('collapsed false não é gravado e grupo sem cor nem recolhimento some, nos dois sentidos', () => {
    const snap = sidecarToSnapshot({
      groups: { core: { collapsed: true }, off: { collapsed: false }, tinto: { color: '#111111', collapsed: false }, vazio: {} },
    });
    expect(snap.groups).toEqual({ core: { collapsed: true }, tinto: { color: '#111111' } });

    const merged = mergeSnapshotIntoSidecar(
      { tables: {} },
      { tables: {}, colors: {}, groups: { core: { collapsed: true }, off: { collapsed: false }, tinto: { color: '#111111', collapsed: false } } }
    );
    expect(merged.groups).toEqual({ core: { collapsed: true }, tinto: { color: '#111111' } });
    const onlyOff = mergeSnapshotIntoSidecar({ groups: { velho: { collapsed: true } } }, { tables: {}, colors: {}, groups: { off: { collapsed: false } } });
    expect(onlyOff).not.toHaveProperty('groups');
  });

  it('local → Y.Map: publica só as chaves movidas que têm posição finita', () => {
    const layout = { tables: { users: { x: 1, y: 2 }, posts: { x: 3, y: 4 }, bad: { x: NaN, y: 0 } } };
    expect(movedPositions(layout, ['users', 'bad', 'ghost'])).toEqual({ users: { x: 1, y: 2 } });
  });

  describe('diffStyle', () => {
    const snap = (colors: Record<string, string>, groups: Record<string, { color?: string; collapsed?: boolean }> = {}) => ({ tables: {}, colors, groups });

    it('detecta cor nova, trocada e removida de tabela', () => {
      const changes = diffStyle(snap({ a: '#111111', b: '#222222' }), snap({ a: '#333333', c: '#444444' }));
      expect(changes).toEqual(
        expect.arrayContaining([
          { kind: 'table_color', key: 'a', color: '#333333' },
          { kind: 'table_color', key: 'b', color: null },
          { kind: 'table_color', key: 'c', color: '#444444' },
        ])
      );
      expect(changes).toHaveLength(3);
    });

    it('detecta cor e collapse de grupo; ausente equivale a não colapsado', () => {
      const changes = diffStyle(snap({}, { g: { color: '#111111' } }), snap({}, { g: { color: '#222222', collapsed: true } }));
      expect(changes).toEqual([
        { kind: 'group_color', key: 'g', color: '#222222' },
        { kind: 'group_collapsed', key: 'g', collapsed: true },
      ]);
      expect(diffStyle(snap({}, { g: {} }), snap({}))).toEqual([]);
    });

    it('layout local defasado (sem cor que a sala já tem) não gera mudança', () => {
      expect(diffStyle(snap({}), snap({}))).toEqual([]);
    });

    it('detecta detail_default e overrides por tabela em sidecarToSnapshot, merge e diffStyle', () => {
      const legacy = sidecarToSnapshot({
        tables: { users: { x: 1, y: 2 } },
        detail: { users: 'keys', tables: 'header', audit: 'header' },
      });
      expect(legacy.detail).toEqual({
        tables: { audit: 'collapsed', tables: 'collapsed', users: 'keys_only' },
      });
      expect(Object.keys(legacy.detail?.tables ?? {})).toEqual(['audit', 'tables', 'users']);

      const canonical = sidecarToSnapshot({
        tables: {},
        detail: { default: 'keys_only', tables: { users: 'full', redundant: 'keys_only' } },
      });
      expect(canonical.detail).toEqual({ default: 'keys_only', tables: { users: 'full' } });

      const merged = mergeSnapshotIntoSidecar({ viewport: { zoom: 1 }, x_future: { ok: true } }, canonical);
      expect(merged.detail).toEqual({ default: 'keys_only', tables: { users: 'full' } });
      expect(merged.x_future).toEqual({ ok: true });
      const cleared = mergeSnapshotIntoSidecar(merged, snap({}));
      expect(cleared).not.toHaveProperty('detail');
      expect(cleared.x_future).toEqual({ ok: true });

      const changes = diffStyle(legacy, canonical);
      expect(changes).toEqual(
        expect.arrayContaining([
          { kind: 'detail_default', level: 'keys_only' },
          { kind: 'table_detail', key: 'audit', level: null },
          { kind: 'table_detail', key: 'tables', level: null },
          { kind: 'table_detail', key: 'users', level: 'full' },
        ]),
      );
    });
  });
});
