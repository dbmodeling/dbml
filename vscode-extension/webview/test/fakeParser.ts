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
/** Corpo de uma tabela (`Table a { x int [pk] \n y int }`); sem corpo, a tabela tem só `id int [pk]`. */
const TABLE_BODY_RE = /Table (\w+) \{([^}]*)\}/g;
const ENUM_RE = /Enum (\w+)/g;
/** `TableGroup nome { a b }`: o corpo lista as tabelas separadas por espaço. */
const GROUP_BODY_RE = /TableGroup (\w+) \{([^}]*)\}/g;
const REF_RE = /Ref: (\w+)\.(\w+) > (\w+)\.(\w+)/g;
const HEADER_H = 44;
const ROW_H = 30;
const CARD_PAD = 4;
/** Altura de um cartão com `rows` linhas visíveis (82 com uma, como antes do nível de detalhe). */
const cardHeight = (rows: number): number => HEADER_H + CARD_PAD + rows * ROW_H + CARD_PAD;
/** Deslocamento da cascata de `copy_offset`. */
const COPY_STEP = 32;
const ENUM_ROW_Y = 300;
const SLOT_X = 400;

const names = (re: RegExp, source: string): string[] => [...source.matchAll(re)].map((m) => m[1]);

interface FakeColumn {
  name: string;
  ty: string;
  pk: boolean;
}

/** Colunas de cada tabela do texto; corpo vazio vale `id int [pk]`. */
function columnsByTable(source: string): Map<string, FakeColumn[]> {
  const out = new Map<string, FakeColumn[]>();
  for (const m of source.matchAll(TABLE_BODY_RE)) {
    const columns = m[2]
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean)
      .map((l) => {
        const [name, ty = 'int'] = l.split(/\s+/);
        return { name, ty, pk: l.includes('[pk]') };
      });
    out.set(m[1], columns.length > 0 ? columns : [{ name: 'id', ty: 'int', pk: true }]);
  }
  return out;
}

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
      const from = payload.from_table as string;
      const to = payload.to_table as string;
      // sem coluna de origem, como `link_tables`: FK `id_<origem>` na tabela-alvo apontando para a PK da origem
      if (!payload.from_col) return appendPatch(source, `\nRef: ${to}.id_${from} > ${from}.id`);
      // arraste (#307): coluna solta ou PK única do destino; sem ela, recusa como o núcleo
      const pks = (columnsByTable(source).get(to) ?? []).filter((c) => c.pk);
      const toCol = (payload.to_col as string) || (pks.length === 1 ? pks[0].name : undefined);
      if (!toCol) throw new Error(`table '${to}' has no single-column primary key: drop on a column`);
      return appendPatch(source, `\nRef: ${from}.${payload.from_col as string} > ${to}.${toCol}`);
    }
    case 'add_column':
      return appendPatch(source, `\n// add_column ${payload.table as string}`);
    case 'rename_table':
      return replacePatch(source, source.replace(`Table ${payload.old_name as string} `, `Table ${payload.new_name as string} `), {
        renamed_table: [payload.old_name as string, payload.new_name as string],
      });
    case 'rename_enum':
      return replacePatch(source, source.replace(`Enum ${payload.old_name as string} `, `Enum ${payload.new_name as string} `));
    case 'ungroup_tables':
      return replacePatch(source, source.replace(/\n?TableGroup .*/, ''));
    case 'paste_tables': {
      const clip = (payload.dbml as string).replace(/\r\n/g, '\n');
      const pasted = [...clip.matchAll(TABLE_BODY_RE)];
      if (pasted.length === 0) throw new Error('no tables to paste');
      const taken = new Set(names(TABLE_RE, source));
      const created: [string, string][] = [];
      let text = '';
      for (const m of pasted) {
        let name = m[1];
        while (taken.has(name)) name = `${name}_copy`;
        taken.add(name);
        created.push([m[1], name]);
        text += `\nTable ${name} {${m[2]}}`;
      }
      return appendPatch(source, text, { created_tables: created });
    }
    case 'duplicate_tables': {
      const taken = new Set(names(TABLE_RE, source));
      const created: [string, string][] = [];
      let text = '';
      for (const origin of payload.names as string[]) {
        let name = `${origin}_copy`;
        while (taken.has(name)) name = `${name}_copy`;
        taken.add(name);
        created.push([origin, name]);
        text += `\nTable ${name} {}`;
      }
      return appendPatch(source, text, { created_tables: created });
    }
    default:
      throw new Error(`comando desconhecido: ${action}`);
  }
}

/** Nível de detalhe canônico (`{ default?, tables? }`), como `Session.set_detail`. */
type FakeDetail = { default?: string; tables?: Record<string, string> };

function hiddenColumns(columns: FakeColumn[], level: string | undefined): string[] {
  if (level === 'collapsed' || level === 'header') return columns.map((c) => c.name);
  if (level === 'keys_only' || level === 'keys') return columns.filter((c) => !c.pk).map((c) => c.name);
  return [];
}

function geometry(source: string, positions: Record<string, WorldPoint> | null | undefined, detail: FakeDetail = {}): SceneGeometry {
  const tableNames = names(TABLE_RE, source);
  const enumNames = names(ENUM_RE, source);
  const pos: Record<string, WorldPoint> = {};
  tableNames.forEach((n, i) => (pos[n] = positions?.[n] ?? { x: i * SLOT_X, y: 0 }));
  enumNames.forEach((n, i) => (pos[`enum:${n}`] = positions?.[`enum:${n}`] ?? { x: i * SLOT_X, y: ENUM_ROW_Y }));
  return {
    positions: pos,
    tables: tableNames.map((name) => {
      const columns = columnsByTable(source).get(name) ?? [];
      const effective = detail.tables?.[name] ?? detail.default;
      const hidden = hiddenColumns(columns, effective);
      return {
        name,
        ...pos[name],
        w: 260,
        h: cardHeight(columns.length - hidden.length),
        tint: null,
        group: null,
        fk_columns: [],
        ...(hidden.length > 0 ? { hidden_columns: hidden } : {}),
      };
    }),
    enums: enumNames.map((name) => ({ name, ...pos[`enum:${name}`], w: 260, h: cardHeight(1), values: [] })),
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
  const detailCalls: FakeDetail[] = [];
  const clipboardCalls: Array<{ source: string; names: string[] }> = [];
  const parser: DbmParser = {
    copy_tables(source, tables) {
      clipboardCalls.push({ source, names: [...tables] });
      const known = new Set(names(TABLE_RE, source));
      const found = tables.filter((t) => known.has(t));
      if (found.length === 0) return undefined;
      const bodies = new Map([...source.matchAll(TABLE_BODY_RE)].map((m) => [m[1], m[2]]));
      return found.map((t) => `Table ${t} {${bodies.get(t) ?? ''}}`).join('\n');
    },
    arrange_cards(cards, how) {
      const left = Math.min(...cards.map((c) => c.x));
      const right = Math.max(...cards.map((c) => c.x + c.w));
      const top = Math.min(...cards.map((c) => c.y));
      const bottom = Math.max(...cards.map((c) => c.y + c.h));
      switch (how) {
        case 'left':
          return cards.map((c) => ({ x: left, y: c.y }));
        case 'right':
          return cards.map((c) => ({ x: right - c.w, y: c.y }));
        case 'center_x':
          return cards.map((c) => ({ x: (left + right) / 2 - c.w / 2, y: c.y }));
        case 'top':
          return cards.map((c) => ({ x: c.x, y: top }));
        case 'bottom':
          return cards.map((c) => ({ x: c.x, y: bottom - c.h }));
        case 'center_y':
          return cards.map((c) => ({ x: c.x, y: (top + bottom) / 2 - c.h / 2 }));
        case 'distribute_x': {
          // espaços iguais entre os cartões, na ordem de x
          const order = cards.map((_, i) => i).sort((a, b) => cards[a].x - cards[b].x);
          const gap = (right - left - cards.reduce((n, c) => n + c.w, 0)) / (cards.length - 1);
          const out = cards.map((c) => ({ x: c.x, y: c.y }));
          let cursor = left;
          for (const i of order) {
            out[i].x = cursor;
            cursor += cards[i].w + gap;
          }
          return out;
        }
        case 'distribute_y': {
          const order = cards.map((_, i) => i).sort((a, b) => cards[a].y - cards[b].y);
          const gap = (bottom - top - cards.reduce((n, c) => n + c.h, 0)) / (cards.length - 1);
          const out = cards.map((c) => ({ x: c.x, y: c.y }));
          let cursor = top;
          for (const i of order) {
            out[i].y = cursor;
            cursor += cards[i].h + gap;
          }
          return out;
        }
        default:
          throw new Error(`Unknown arrangement '${how}'`);
      }
    },
    copy_offset(sources, taken) {
      for (let k = 1; ; k++) {
        const offset = COPY_STEP * k;
        if (sources.every((s) => !taken.some((t) => t.x === s.x + offset && t.y === s.y + offset))) return offset;
      }
    },
    layout_metrics: () => FAKE_METRICS,
    table_colors: () => ['#111111', '#222222'],
    apply_command: applyFakeCommand,
    Session: function () {
      let current = '';
      let detail: FakeDetail = {};
      const session: SceneSession = {
        analyze(source): SceneAnalysis {
          sources.push(source);
          current = source;
          return {
            diagnostics: source.includes('ERRO')
              ? [{ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 4 } }, severity: 'error', message: 'quebrado' }]
              : [],
            schema: {
              tables: names(TABLE_RE, source).map((name) => ({
                name,
                columns: columnsByTable(source).get(name) ?? [{ name: 'id', ty: 'int', pk: true }],
              })),
              groups: [...source.matchAll(GROUP_BODY_RE)].map((m) => ({ name: m[1], tables: m[2].split(/\s+/).filter(Boolean) })),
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
          return geometry(source, positions, detail);
        },
        set_detail(levels) {
          detail = { ...levels };
          detailCalls.push(detail);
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
  return { parser, sources, routeCalls, detailCalls, clipboardCalls };
}
