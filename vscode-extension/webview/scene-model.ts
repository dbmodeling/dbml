import { refLabel } from '../shared/outline.js';
import {
  CARDINALITY_ENDS,
  CARDINALITY_LABEL,
  DRAW,
  ENUM_KEY_PREFIX,
  GROUPED_LINK_KIND,
  LABEL,
  NODE_KIND,
  NODE_REF_BLOCK,
  QUALIFIER_SEPARATOR,
  type NodeKind,
} from './constants.js';
import type {
  GroupBlock,
  GroupBox,
  GroupedLink,
  LayoutMetrics,
  Rect,
  RoutedEdge,
  RoutedLineageEdge,
  SceneAnalysis,
  SceneGeometry,
  SchemaRef,
  SchemaTable,
  WorldPoint,
} from './scene-types.js';
import { unionRects } from './viewport.js';

export interface RowModel {
  name: string;
  type: string;
  pk: boolean;
  fk: boolean;
}

interface NodeBase extends Rect {
  /** Chave única do elemento (nome qualificado da tabela/enum, nome do grupo, chave da aresta). */
  id: string;
  /** Texto do `aria-label`. */
  label: string;
}

export interface TableModel extends NodeBase {
  name: string;
  color: string;
  /** Total de colunas da tabela (o contador do cabeçalho), inclusive as que o detalhe esconde. */
  count: number;
  /** Só as colunas visíveis no nível de detalhe atual. */
  rows: RowModel[];
  /** Quantas colunas o nível de detalhe esconde (0 = cartão completo). */
  hidden: number;
  /** Grupo recolhido que esconde a tabela (ausente = visível no canvas). */
  collapsedIn?: string;
}

/** Bloco de um grupo recolhido (`id` = nome do grupo). */
export interface BlockModel extends NodeBase {
  color: string;
  /** Quantidade de tabelas escondidas. */
  count: number;
  /** Nomes qualificados das tabelas escondidas. */
  tables: string[];
}

/** Ponta de uma ligação agrupada: tabela visível ou bloco. */
export interface LinkEnd {
  kind: typeof NODE_KIND.TABLE | typeof NODE_KIND.BLOCK;
  id: string;
}

/** Ligação que toca um bloco: só desenho (sem seleção nem edição), com contador. */
export interface GroupedLinkModel {
  id: string;
  kind: GroupedLink['kind'];
  from: LinkEnd;
  to: LinkEnd;
  count: number;
  path: string;
  bounds: Rect;
  counterPos: WorldPoint;
  /** Cor declarada (linhagem); ausente = cor do tema. */
  color: string | undefined;
  /** Pontas da rota (`a` em `from`, `b` em `to`) e o lado de cada uma. */
  a: WorldPoint & { side: number };
  b: WorldPoint & { side: number };
  /** Cardinalidade nas pontas, só quando a ligação representa uma relação única (D5: desenho normal). */
  ends?: { startLabel: string; startPos: WorldPoint; endLabel: string; endPos: WorldPoint };
}

export interface EnumModel extends NodeBase {
  values: string[];
}

export interface GroupModel extends NodeBase {
  color: string;
}

export interface EdgeModel {
  id: string;
  fromTable: string;
  fromCol: string;
  toTable: string;
  toCol: string;
  /** `orders.user_id → users.id`: o mesmo texto que o host usa para pedir `reveal` de uma relação. */
  refLabel: string;
  path: string;
  /** Caixa envolvente dos pontos da rota (usada no culling). */
  bounds: Rect;
  label: string;
  startLabel: string;
  startLabelPos: WorldPoint;
  endLabel: string;
  endLabelPos: WorldPoint;
}

/** Aresta de linhagem: só desenho, sem seleção. */
export interface LineageModel {
  path: string;
  arrow: string;
  /** Cor declarada no `Dep`; ausente = cor do tema. */
  color: string | undefined;
  label: string;
}

/** Cena pronta para desenhar: dados puros, sem DOM. */
export interface SceneModel {
  groups: GroupModel[];
  /** Só as tabelas visíveis; as escondidas por um grupo recolhido ficam em `hidden`. */
  tables: TableModel[];
  /** Tabelas escondidas por grupos recolhidos: não são desenhadas nem selecionáveis, mas guardam a posição. */
  hidden: TableModel[];
  /** Blocos dos grupos recolhidos. */
  blocks: BlockModel[];
  /** Ligações que tocam um bloco. */
  groupedLinks: GroupedLinkModel[];
  enums: EnumModel[];
  edges: EdgeModel[];
  lineage: LineageModel[];
  /** Limites de tudo que é desenhado (para "ajustar à tela"); `undefined` com cena vazia. */
  bounds: Rect | undefined;
  metrics: LayoutMetrics;
  /** Distância do topo do cartão até o topo da primeira linha. */
  rowTop: number;
}

export interface BuildSceneInput {
  analysis: SceneAnalysis;
  scene: SceneGeometry;
  metrics: LayoutMetrics;
  /** `table_colors()`: cor de cabeçalho usada quando a tabela não tem cor nem grupo. */
  palette: readonly string[];
}

export const columnsLabel = (count: number): string =>
  `${count} ${count === 1 ? LABEL.COLUMN_ONE : LABEL.COLUMN_MANY}`;
export const valuesLabel = (count: number): string => `${count} ${count === 1 ? LABEL.VALUE_ONE : LABEL.VALUE_MANY}`;
/** `+12 colunas`: quantas colunas o cartão recolhido esconde. */
export const hiddenColumnsLabel = (hidden: number): string => `${LABEL.HIDDEN_PREFIX}${columnsLabel(hidden)}`;
export const tableLabel = (name: string, columns: number, hidden = 0): string =>
  `${LABEL.TABLE} ${name}, ${columnsLabel(columns)}${hidden > 0 ? `, ${hiddenColumnsLabel(hidden)}` : ''}`;
export const enumLabel = (name: string, values: number): string => `${LABEL.ENUM} ${name}, ${valuesLabel(values)}`;
const groupLabel = (name: string): string => `${LABEL.GROUP} ${name}`;
const edgeKey = (e: RoutedEdge): string =>
  `${e.from_table}${QUALIFIER_SEPARATOR}${e.from_col}->${e.to_table}${QUALIFIER_SEPARATOR}${e.to_col}`;
const edgeLabel = (e: RoutedEdge): string =>
  `${LABEL.RELATION} ${e.from_table}${QUALIFIER_SEPARATOR}${e.from_col} ${LABEL.TO} ${e.to_table}${QUALIFIER_SEPARATOR}${e.to_col}, ${e.cardinality}`;

const qualifiedName = (t: SchemaTable): string => (t.schema ? `${t.schema}${QUALIFIER_SEPARATOR}${t.name}` : t.name);

function pointsBounds(points: readonly WorldPoint[]): Rect {
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => p.y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

const linkEnd = (ref: GroupedLink['from']): LinkEnd => ({
  kind: ref.kind === NODE_REF_BLOCK ? NODE_KIND.BLOCK : NODE_KIND.TABLE,
  id: ref.name,
});
const endKey = (end: LinkEnd): string => `${end.kind}${QUALIFIER_SEPARATOR}${end.id}`;

/** Ligações agrupadas do núcleo -> modelos (também a cada quadro do arrasto, com `route_grouped_links`). */
export function buildGroupedLinkModels(routed: readonly GroupedLink[]): GroupedLinkModel[] {
  return routed
    .filter((l) => l.points.length > 0)
    .map((l) => {
      const from = linkEnd(l.from);
      const to = linkEnd(l.to);
      return {
        id: `${l.kind}:${endKey(from)}->${endKey(to)}`,
        kind: l.kind,
        from,
        to,
        count: l.count,
        path: l.svg_path,
        bounds: pointsBounds(l.points),
        counterPos: l.label_pos,
        color: l.color ?? undefined,
        a: { x: l.ax, y: l.ay, side: l.sa },
        b: { x: l.bx, y: l.by, side: l.sb },
      };
    });
}

const refTable = (end: { schema?: string | null; table: string }): string =>
  end.schema ? `${end.schema}${QUALIFIER_SEPARATOR}${end.table}` : end.table;
const sameEnd = (a: LinkEnd, b: LinkEnd): boolean => a.kind === b.kind && a.id === b.id;

/**
 * D5: ligação de bloco com uma relação só mantém o desenho normal. Acha a relação do esquema que ela
 * representa (cada ponta vira o bloco do grupo recolhido que a esconde) e põe a cardinalidade nas pontas,
 * na orientação da rota. `collapsedIn` diz em que bloco está cada tabela escondida.
 */
export function withLinkCardinality(
  links: readonly GroupedLinkModel[],
  refs: readonly SchemaRef[],
  collapsedIn: ReadonlyMap<string, string>
): GroupedLinkModel[] {
  const nodeOf = (table: string): LinkEnd => {
    const group = collapsedIn.get(table);
    return group === undefined ? { kind: NODE_KIND.TABLE, id: table } : { kind: NODE_KIND.BLOCK, id: group };
  };
  return links.map((l) => {
    if (l.kind !== GROUPED_LINK_KIND.RELATION || l.count !== 1) return l;
    for (const ref of refs) {
      const from = nodeOf(refTable(ref.from));
      const to = nodeOf(refTable(ref.to));
      const forward = sameEnd(from, l.from) && sameEnd(to, l.to);
      if (!forward && !(sameEnd(from, l.to) && sameEnd(to, l.from))) continue;
      const labels = CARDINALITY_ENDS[ref.kind];
      if (!labels) return l;
      const [startLabel, endLabel] = forward ? labels : [labels[1], labels[0]];
      const at = (p: WorldPoint & { side: number }, dx: number): WorldPoint => ({ x: p.x + p.side * dx, y: p.y - CARDINALITY_LABEL.DY });
      return {
        ...l,
        ends: { startLabel, startPos: at(l.a, CARDINALITY_LABEL.START_DX), endLabel, endPos: at(l.b, CARDINALITY_LABEL.END_DX) },
      };
    }
    return l;
  });
}

/** Grupo recolhido de cada tabela escondida do modelo. */
export const collapsedMembership = (model: Pick<SceneModel, 'hidden'>): Map<string, string> =>
  new Map(model.hidden.flatMap((t) => (t.collapsedIn === undefined ? [] : [[t.id, t.collapsedIn] as [string, string]])));

/** Rotas do núcleo -> modelos de aresta (também usado a cada quadro do arrasto, com `route_edges`). */
export function buildEdgeModels(routed: readonly RoutedEdge[]): EdgeModel[] {
  return routed
    .filter((e) => e.points.length > 0)
    .map((e) => ({
      id: edgeKey(e),
      fromTable: e.from_table,
      fromCol: e.from_col,
      toTable: e.to_table,
      toCol: e.to_col,
      refLabel: refLabel({
        from: { table: e.from_table, columns: [e.from_col] },
        to: { table: e.to_table, columns: [e.to_col] },
        relation: e.cardinality,
      }),
      path: e.svg_path,
      bounds: pointsBounds(e.points),
      label: edgeLabel(e),
      startLabel: e.start_label,
      startLabelPos: e.start_label_pos,
      endLabel: e.end_label,
      endLabelPos: e.end_label_pos,
    }));
}

const lineageEnd = (table: string, column?: string | null): string =>
  column ? `${table}${QUALIFIER_SEPARATOR}${column}` : table;

/** Rotas de linhagem do núcleo -> modelos, com a seta encostada no destino. */
export function buildLineageModels(routed: readonly RoutedLineageEdge[]): LineageModel[] {
  return routed
    .filter((e) => e.svg_path)
    .map((e) => {
      const x = e.bx + e.sb * DRAW.LINEAGE_ARROW;
      const dy = DRAW.LINEAGE_ARROW * DRAW.LINEAGE_ARROW_RATIO;
      return {
        path: e.svg_path,
        arrow: `M ${x} ${e.by - dy} L ${e.bx} ${e.by} L ${x} ${e.by + dy}`,
        color: e.color ?? undefined,
        label: `${LABEL.LINEAGE} ${lineageEnd(e.upstream_table, e.upstream_column)} ${LABEL.TO} ${lineageEnd(e.downstream_table, e.downstream_column)}`,
      };
    });
}

/** Junta o esquema (colunas) e a cena geométrica (posições, rotas) num modelo só de dados. */
export function buildSceneModel({ analysis, scene, metrics, palette }: BuildSceneInput): SceneModel {
  const schemaByName = new Map(analysis.schema.tables.map((t) => [qualifiedName(t), t]));
  const groupColor = new Map<string, string>(scene.groups.map((g: GroupBox) => [g.name, g.color]));

  const all: TableModel[] = scene.tables.map((visual, index) => {
    const columns = schemaByName.get(visual.name)?.columns ?? [];
    const fkColumns = new Set(visual.fk_columns);
    const hiddenNames = new Set(visual.hidden_columns ?? []);
    const rows = columns
      .filter((c) => !hiddenNames.has(c.name))
      .map((c) => ({ name: c.name, type: c.ty, pk: c.pk, fk: Boolean(c.fk) || fkColumns.has(c.name) }));
    const color =
      visual.tint ?? (visual.group ? groupColor.get(visual.group) : undefined) ?? palette[index % Math.max(1, palette.length)] ?? '';
    return {
      id: visual.name,
      name: visual.name,
      x: visual.x,
      y: visual.y,
      w: visual.w,
      h: visual.h,
      color,
      count: columns.length,
      rows,
      hidden: columns.length - rows.length,
      label: tableLabel(visual.name, columns.length, columns.length - rows.length),
      ...(visual.collapsed_in ? { collapsedIn: visual.collapsed_in } : {}),
    };
  });
  const tables = all.filter((t) => t.collapsedIn === undefined);
  const hidden = all.filter((t) => t.collapsedIn !== undefined);
  const blocks: BlockModel[] = (scene.blocks ?? []).map((b: GroupBlock) => ({
    id: b.group,
    x: b.x,
    y: b.y,
    w: b.w,
    h: b.h,
    color: b.color,
    count: b.count,
    tables: b.tables,
    label: `${LABEL.GROUP} ${b.group}`,
  }));

  const enums: EnumModel[] = (scene.enums ?? []).map((e) => ({
    id: e.name,
    x: e.x,
    y: e.y,
    w: e.w,
    h: e.h,
    values: e.values,
    label: enumLabel(e.name, e.values.length),
  }));

  const groups: GroupModel[] = scene.groups.map((g) => ({
    id: g.name,
    x: g.x,
    y: g.y,
    w: g.w,
    h: g.h,
    color: g.color,
    label: groupLabel(g.name),
  }));

  const edges = buildEdgeModels(scene.edges);

  return {
    groups,
    tables,
    hidden,
    blocks,
    groupedLinks: withLinkCardinality(
      buildGroupedLinkModels(scene.grouped_links ?? []),
      analysis.schema.refs ?? [],
      collapsedMembership({ hidden })
    ),
    enums,
    edges,
    lineage: buildLineageModels(scene.lineage_edges ?? []),
    bounds: unionRects([...groups, ...tables, ...enums, ...blocks]),
    metrics,
    rowTop: rowTopOf(metrics),
  };
}

/** Y (local ao cartão) onde começa a primeira linha de colunas. */
export const rowTopOf = (metrics: LayoutMetrics): number => metrics.header_h + metrics.row_top_offset;

/** Y (local ao cartão) do centro da linha da coluna `index`: âncora das arestas e da alça de ligação. */
export const columnAnchorY = (metrics: LayoutMetrics, index: number): number => rowTopOf(metrics) + metrics.row_h * index + metrics.row_h / 2;

/** Chave de posição de um enum no sidecar e em `SceneGeometry.positions`. */
export const enumPositionKey = (name: string): string => `${ENUM_KEY_PREFIX}${name}`;

/** Caixa (mundo) de um elemento da cena, para centralizar e enquadrar. */
export function boundsOfNode(model: SceneModel, kind: NodeKind, id: string): Rect | undefined {
  const byId = <T extends { id: string }>(list: readonly T[]): T | undefined => list.find((n) => n.id === id);
  switch (kind) {
    case NODE_KIND.TABLE:
      return byId(model.tables);
    case NODE_KIND.ENUM:
      return byId(model.enums);
    case NODE_KIND.GROUP:
      return byId(model.groups);
    case NODE_KIND.EDGE:
      return byId(model.edges)?.bounds;
    case NODE_KIND.BLOCK:
      return byId(model.blocks);
  }
}

/** Caixa de uma tabela como aparece agora: o cartão ou, se escondida, o bloco do grupo (presença da sala). */
export function boundsOfTableOrBlock(model: SceneModel, table: string): Rect | undefined {
  const visible = model.tables.find((t) => t.id === table);
  if (visible) return visible;
  const group = model.hidden.find((t) => t.id === table)?.collapsedIn;
  return group === undefined ? undefined : model.blocks.find((b) => b.id === group);
}

/** Posição de cada cartão (tabelas por nome qualificado, enums com o prefixo do sidecar). */
export function cardPositions(model: SceneModel): Record<string, WorldPoint> {
  const out: Record<string, WorldPoint> = {};
  for (const t of [...model.tables, ...model.hidden]) out[t.id] = { x: t.x, y: t.y };
  for (const e of model.enums) out[enumPositionKey(e.id)] = { x: e.x, y: e.y };
  return out;
}
