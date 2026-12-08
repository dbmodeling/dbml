import { describe, expect, it, vi } from 'vitest';
import { ScenePipeline } from './scene-pipeline.js';
import type { DbmParser, LayoutMetrics, SceneAnalysis, SceneGeometry, SceneSession, WorldPoint } from './scene-types.js';

const METRICS = { card_w: 260, header_h: 44, row_h: 30, group_pad: 32, card_footer_h: 8, row_top_offset: 4 } as LayoutMetrics;

const analysis: SceneAnalysis = {
  diagnostics: [],
  schema: {
    tables: [
      { name: 'a', columns: [{ name: 'id', ty: 'int', pk: true }] },
      { name: 'b', columns: [{ name: 'id', ty: 'int', pk: true }] },
    ],
    groups: [],
  },
};

function fakeParser() {
  const calls: Array<Record<string, WorldPoint> | null | undefined> = [];
  const free = vi.fn();
  const session: SceneSession = {
    analyze: vi.fn(() => analysis),
    compute_scene(_source, positions) {
      calls.push(positions);
      const pos = positions ?? { a: { x: 10, y: 10 }, b: { x: 400, y: 10 } };
      const scene: SceneGeometry = {
        positions: pos,
        tables: analysis.schema.tables.map((t) => ({ name: t.name, ...pos[t.name], w: 260, h: 82, tint: null, group: null, fk_columns: [] })),
        groups: [],
        edges: [],
      };
      return scene;
    },
    route_edges: () => [],
    free,
  };
  const parser: DbmParser = {
    layout_metrics: () => METRICS,
    table_colors: () => ['#111111'],
    apply_command: () => ({ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 0 } }, new_text: '' }),
    Session: function () {
      return session;
    } as unknown as DbmParser['Session'],
  };
  return { parser, session, calls, free };
}

describe('ScenePipeline', () => {
  it('sem sidecar usa o auto-layout do núcleo (positions nulas) e uma única cena', () => {
    const { parser, calls } = fakeParser();
    const model = new ScenePipeline(parser).compute('src', null);
    expect(calls).toEqual([null]);
    expect(model.tables.map((t) => [t.id, t.x, t.y])).toEqual([
      ['a', 10, 10],
      ['b', 400, 10],
    ]);
  });

  it('sidecar completo é usado como está, sem pedir auto-layout', () => {
    const { parser, calls } = fakeParser();
    const layout = { tables: { a: { x: 1, y: 2 }, b: { x: 3, y: 4 } } };
    const model = new ScenePipeline(parser).compute('src', layout);
    expect(calls).toEqual([{ a: { x: 1, y: 2 }, b: { x: 3, y: 4 } }]);
    expect(model.tables.map((t) => [t.x, t.y])).toEqual([
      [1, 2],
      [3, 4],
    ]);
  });

  it('sidecar parcial: tabelas ausentes caem no auto-layout e as salvas vencem', () => {
    const { parser, calls } = fakeParser();
    const model = new ScenePipeline(parser).compute('src', { tables: { a: { x: 1, y: 2 } } });
    expect(calls).toEqual([null, { a: { x: 1, y: 2 }, b: { x: 400, y: 10 } }]);
    expect(model.tables.map((t) => [t.id, t.x, t.y])).toEqual([
      ['a', 1, 2],
      ['b', 400, 10],
    ]);
  });

  it('usa métricas e paleta do núcleo e uma análise por versão do texto', () => {
    const { parser, session } = fakeParser();
    const pipeline = new ScenePipeline(parser);
    expect(pipeline.compute('src', null).metrics).toBe(METRICS);
    expect(session.analyze).toHaveBeenCalledTimes(1);
  });

  it('dispose libera a sessão Wasm', () => {
    const { parser, free } = fakeParser();
    new ScenePipeline(parser).dispose();
    expect(free).toHaveBeenCalledTimes(1);
  });
});
