import type { DbmParser, LayoutMetrics, SceneAnalysis, SceneGeometry, SceneSession, WorldPoint } from '../scene-types.js';

export const FAKE_METRICS = { card_w: 260, header_h: 44, row_h: 30, group_pad: 32, card_footer_h: 8, row_top_offset: 4 } as LayoutMetrics;

/** Parser Wasm de mentira: uma tabela por linha `Table <nome>` do texto, em fila horizontal. */
export function fakeParser() {
  const sources: string[] = [];
  const parser: DbmParser = {
    layout_metrics: () => FAKE_METRICS,
    table_colors: () => ['#111111', '#222222'],
    Session: function () {
      const session: SceneSession = {
        analyze(source): SceneAnalysis {
          sources.push(source);
          return {
            diagnostics: [],
            schema: {
              tables: [...source.matchAll(/Table (\w+)/g)].map((m) => ({ name: m[1], columns: [{ name: 'id', ty: 'int', pk: true }] })),
              groups: [],
            },
          };
        },
        compute_scene(source, positions): SceneGeometry {
          const names = [...source.matchAll(/Table (\w+)/g)].map((m) => m[1]);
          const pos: Record<string, WorldPoint> = positions ?? Object.fromEntries(names.map((n, i) => [n, { x: i * 400, y: 0 }]));
          return {
            positions: pos,
            tables: names.map((name) => ({ name, ...(pos[name] ?? { x: 0, y: 0 }), w: 260, h: 82, tint: null, group: null, fk_columns: [] })),
            groups: [],
            edges: [],
          };
        },
        free() {},
      };
      return session;
    } as unknown as DbmParser['Session'],
  };
  return { parser, sources };
}
