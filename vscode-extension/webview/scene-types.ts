/**
 * Formas dos dados que o `dbml-wasm` devolve ao webview (JSON simples, sem `Map`).
 * Espelham `crates/dbml-wasm/src/types/` e `crates/core/schema`; só os campos usados no desenho.
 */

export interface WorldPoint {
  x: number;
  y: number;
}

/** Retângulo em coordenadas de mundo (ou de tela, conforme o contexto). */
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Size {
  w: number;
  h: number;
}

/** `layout_metrics()`: geometria canônica em px de mundo. */
export interface LayoutMetrics {
  card_w: number;
  header_h: number;
  row_h: number;
  group_pad: number;
  card_footer_h: number;
  row_top_offset: number;
  enum_columns: number;
  enum_gap_x: number;
  enum_base_gap: number;
  route_gap: number;
  corner_radius: number;
}

export interface SchemaColumn {
  name: string;
  ty: string;
  pk: boolean;
  fk?: boolean;
}

export interface SchemaTable {
  name: string;
  schema?: string | null;
  columns: SchemaColumn[];
  color?: string | null;
}

export interface SchemaGroup {
  name: string;
  tables: string[];
  color?: string | null;
}

/** Retorno de `Session.analyze` / `parse_and_analyze` (só o que o desenho precisa). */
export interface SceneAnalysis {
  schema: { tables: SchemaTable[]; groups: SchemaGroup[] };
  diagnostics: unknown[];
}

export interface TableVisual {
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  tint?: string | null;
  group?: string | null;
  fk_columns: string[];
}

export interface EnumVisual {
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  values: string[];
}

export interface GroupBox {
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
}

export interface RoutedEdge {
  from_table: string;
  from_col: string;
  to_table: string;
  to_col: string;
  points: WorldPoint[];
  svg_path: string;
  start_label: string;
  start_label_pos: WorldPoint;
  end_label: string;
  end_label_pos: WorldPoint;
  cardinality: string;
}

/** Retorno de `Session.compute_scene` / `compute_scene`. */
export interface SceneGeometry {
  positions: Record<string, WorldPoint>;
  tables: TableVisual[];
  enums?: EnumVisual[];
  groups: GroupBox[];
  edges: RoutedEdge[];
}

/** Sessão Wasm: analisa uma vez por versão do texto e reaproveita na cena. */
export interface SceneSession {
  analyze(source: string): SceneAnalysis;
  compute_scene(source: string, positions: Record<string, WorldPoint> | null | undefined): SceneGeometry;
  free(): void;
}

/** O que o `dbml-wasm.bundle.js` expõe em `window.DbModelingParser` e o renderer consome. */
export interface DbmParser {
  layout_metrics(): LayoutMetrics;
  table_colors(): string[];
  Session: new () => SceneSession;
}
