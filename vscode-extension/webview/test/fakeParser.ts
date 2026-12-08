import type {
  DbmParser,
  LayoutMetrics,
  RoutedEdge,
  SceneAnalysis,
  SceneGeometry,
  SceneSession,
  TextPatch,
  WorldPoint,
} from '../scene-types.js';

export const FAKE_METRICS = { card_w: 260, header_h: 44, row_h: 30, group_pad: 32, card_footer_h: 8, row_top_offset: 4 } as LayoutMetrics;

const TABLE_RE = /Table (\w+)/g;
const ENUM_RE = /Enum (\w+)/g;
const REF_RE = /Ref: (\w+)\.(\w+) > (\w+)\.(\w+)/g;
const CARD_H = 82;
const ENUM_ROW_Y = 300;
const SLOT_X = 400;

const names = (re: RegExp, source: string): string[] => [...source.matchAll(re)].map((m) => m[1]);

function endOf(source: string): { line: number; character: number } {
  const lines = source.split('\n');
  return { line: lines.length - 1, character: lines[lines.length - 1].length };
}

/** Anexa `text` ao fim do documento (suficiente para os testes do webview). */
function appendPatch(source: string, text: string, extra: Partial<TextPatch> = {}): TextPatch {
  const end = endOf(source);
  return { range: { start: end, end }, new_text: text, updated_source: source + text, ...extra };
}

/** Troca o documento inteiro por `updated` (patch de teste; o núcleo real devolve o diff mínimo). */
function replacePatch(source: string, updated: string, extra: Partial<TextPatch> = {}): TextPatch {
  return { range: { start: { line: 0, character: 0 }, end: endOf(source) }, new_text: updated, updated_source: updated, ...extra };
}

interface FakeCommand {
  action: string;
  payload: Record<string, unknown>;
}

function applyFakeCommand(source: string, command: unknown): TextPatch {
  const { action, payload } = command as FakeCommand;
  switch (action) {
    case 'add_table': {
      const name = `new_table_${names(TABLE_RE, source).length + 1}`;
      return appendPatch(source, `\nTable ${name} {}`, { created_table: name });
    }
    case 'add_enum': {
      const name = `new_enum_${names(ENUM_RE, source).length + 1}`;
      return appendPatch(source, `\nEnum ${name} {}`, { created_enum: name });
    }
    case 'delete_tables': {
      let updated = source;
      for (const n of payload.names as string[]) updated = updated.replace(new RegExp(`\\n?Table ${n} \\{\\}`), '');
      return replacePatch(source, updated);
    }
    case 'delete_enum':
      return replacePatch(source, source.replace(new RegExp(`\\n?Enum ${payload.name as string} \\{\\}`), ''));
    case 'delete_ref':
      return replacePatch(source, source.replace(/\n?Ref: .*/, ''));
    case 'group_tables':
      return appendPatch(source, `\nTableGroup g { ${(payload.tables as string[]).join(' ')} }`, { should_relayout: true });
    case 'add_ref': {
      // como `link_tables`: FK `id_<origem>` na tabela-alvo apontando para a PK da origem
      const from = payload.from_table as string;
      return appendPatch(source, `\nRef: ${payload.to_table as string}.id_${from} > ${from}.id`);
    }
    case 'add_column':
      return appendPatch(source, `\n// add_column ${payload.table as string}`);
    case 'rename_table':
      return replacePatch(source, source.replace(`Table ${payload.old_name as string} `, `Table ${payload.new_name as string} `));
    case 'rename_enum':
      return replacePatch(source, source.replace(`Enum ${payload.old_name as string} `, `Enum ${payload.new_name as string} `));
    case 'ungroup_tables':
      return replacePatch(source, source.replace(/\n?TableGroup .*/, ''));
    default:
      throw new Error(`comando desconhecido: ${action}`);
  }
}

function geometry(source: string, positions: Record<string, WorldPoint> | null | undefined): SceneGeometry {
  const tableNames = names(TABLE_RE, source);
  const enumNames = names(ENUM_RE, source);
  const pos: Record<string, WorldPoint> = {};
  tableNames.forEach((n, i) => (pos[n] = positions?.[n] ?? { x: i * SLOT_X, y: 0 }));
  enumNames.forEach((n, i) => (pos[`enum:${n}`] = positions?.[`enum:${n}`] ?? { x: i * SLOT_X, y: ENUM_ROW_Y }));
  return {
    positions: pos,
    tables: tableNames.map((name) => ({ name, ...pos[name], w: 260, h: CARD_H, tint: null, group: null, fk_columns: [] })),
    enums: enumNames.map((name) => ({ name, ...pos[`enum:${name}`], w: 260, h: CARD_H, values: [] })),
    groups: [],
    edges: routeEdges(source, pos),
  };
}

function routeEdges(source: string, pos: Record<string, WorldPoint>): RoutedEdge[] {
  return [...source.matchAll(REF_RE)]
    .filter((m) => pos[m[1]] && pos[m[3]])
    .map((m) => {
      const from = pos[m[1]];
      const to = pos[m[3]];
      const points = [
        { x: from.x + 260, y: from.y + 40 },
        { x: to.x, y: to.y + 40 },
      ];
      return {
        from_table: m[1],
        from_col: m[2],
        to_table: m[3],
        to_col: m[4],
        points,
        svg_path: `M ${points[0].x} ${points[0].y} L ${points[1].x} ${points[1].y}`,
        start_label: 'N',
        start_label_pos: points[0],
        end_label: '1',
        end_label_pos: points[1],
        cardinality: 'N:1',
      };
    });
}

/**
 * Parser Wasm de mentira: uma tabela por `Table <nome>`, um enum por `Enum <nome>` e uma relação por
 * `Ref: a.x > b.y` do texto, em fila horizontal. `apply_command` só anexa/remove blocos de texto.
 */
export function fakeParser() {
  const sources: string[] = [];
  const routeCalls: Array<Record<string, WorldPoint>> = [];
  const parser: DbmParser = {
    layout_metrics: () => FAKE_METRICS,
    table_colors: () => ['#111111', '#222222'],
    apply_command: applyFakeCommand,
    Session: function () {
      let current = '';
      const session: SceneSession = {
        analyze(source): SceneAnalysis {
          sources.push(source);
          current = source;
          return {
            diagnostics: source.includes('ERRO')
              ? [{ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 4 } }, severity: 'error', message: 'quebrado' }]
              : [],
            schema: {
              tables: names(TABLE_RE, source).map((name) => ({ name, columns: [{ name: 'id', ty: 'int', pk: true }] })),
              groups: [],
              enums: names(ENUM_RE, source).map((name) => ({ name, values: [{ name: 'a' }] })),
              refs: [...source.matchAll(REF_RE)].map((m) => ({
                from: { table: m[1], column: m[2], columns: [m[2]] },
                to: { table: m[3], column: m[4], columns: [m[4]] },
                kind: 'ManyToOne',
              })),
            },
          };
        },
        compute_scene(source, positions): SceneGeometry {
          return geometry(source, positions);
        },
        route_edges(positions) {
          routeCalls.push(JSON.parse(JSON.stringify(positions)));
          return routeEdges(current, positions);
        },
        free() {},
      };
      return session;
    } as unknown as DbmParser['Session'],
  };
  return { parser, sources, routeCalls };
}
