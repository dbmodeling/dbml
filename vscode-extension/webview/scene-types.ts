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

export interface SchemaIndexColumn {
  kind: 'column' | 'expression';
  value: string;
}

export interface SchemaIndex {
  columns: SchemaIndexColumn[];
  unique?: boolean;
  pk?: boolean;
  name?: string | null;
  index_type?: string | null;
}

/** `schema::CustomProperty`. */
export interface CustomProperty {
  key: string;
  value: string;
}

/** `schema::RecordsPage` (só o que o Properties usa). */
export interface RecordsPage {
  columns: string[];
  /** Fonte DBML exata de cada célula. */
  literals: string[][];
  total_rows: number;
}

export interface SchemaColumn {
  name: string;
  ty: string;
  pk: boolean;
  fk?: boolean;
  not_null?: boolean;
  unique?: boolean;
  default_value?: string | null;
  check?: string | null;
  note?: string | null;
  /** `TablePartial` de onde a coluna veio. */
  origin?: string | null;
  properties?: Record<string, CustomProperty>;
}

export interface SchemaTable {
  name: string;
  schema?: string | null;
  columns: SchemaColumn[];
  color?: string | null;
  note?: string | null;
  indexes?: SchemaIndex[];
  properties?: Record<string, CustomProperty>;
  record_count?: number;
}

export interface SchemaGroup {
  name: string;
  tables: string[];
  color?: string | null;
  properties?: Record<string, CustomProperty>;
}

export interface SchemaEndpoint {
  schema?: string | null;
  table: string;
  column: string;
  columns?: string[];
}

/** `kind` é o nome da variante Rust (`ManyToOne`, `OneToMany`, `OneToOne`, `ManyToMany`). */
export interface SchemaRef {
  from: SchemaEndpoint;
  to: SchemaEndpoint;
  kind: string;
  on_delete?: string | null;
  on_update?: string | null;
}

export interface SchemaEnum {
  schema?: string | null;
  name: string;
  values: { name: string }[];
}

/** Posição LSP (UTF-16), como o `dbml-wasm` devolve nos diagnósticos. */
export interface TextPosition {
  line: number;
  character: number;
}

export interface AnalysisDiagnostic {
  range: { start: TextPosition; end: TextPosition };
  severity: string;
  message: string;
}

/** Retorno de `Session.analyze` / `parse_and_analyze` (só o que o webview usa). */
export interface SceneAnalysis {
  schema: { tables: SchemaTable[]; groups: SchemaGroup[]; refs?: SchemaRef[]; enums?: SchemaEnum[] };
  diagnostics: AnalysisDiagnostic[];
}

/** Retorno de `apply_command`: patch textual mínimo mais metadados de UI. */
export interface TextPatch {
  range: { start: TextPosition; end: TextPosition };
  new_text: string;
  updated_source?: string;
  created_table?: string;
  created_column?: [string, string];
  renamed_table?: [string, string];
  created_enum?: string;
  renamed_enum?: [string, string];
  should_relayout?: boolean;
  /** `paste_tables` e `duplicate_tables`: `[origem, novo]` de cada tabela criada, na ordem do texto colado. */
  created_tables?: [string, string][];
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
  /** Colunas que o nível de detalhe do cartão esconde (ausente = todas visíveis); `h` já é a altura visível. */
  hidden_columns?: string[];
  /** Grupo recolhido que esconde esta tabela (ausente/`null` = visível). A posição continua valendo (D8). */
  collapsed_in?: string | null;
}

/** Bloco de um grupo recolhido: ocupa o canto superior esquerdo da área das tabelas escondidas. */
export interface GroupBlock {
  group: string;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Cor resolvida do grupo (`#rrggbb`). */
  color: string;
  /** Quantidade de tabelas escondidas. */
  count: number;
  /** Nomes qualificados das tabelas escondidas. */
  tables: string[];
}

/** Nó visível de uma ligação: tabela (nome qualificado) ou bloco (nome do grupo). */
export interface NodeRef {
  kind: 'table' | 'group_block';
  name: string;
}

/** Ligação que toca um bloco: as relações (ou a linhagem) do mesmo par de nós viram uma, com contador. */
export interface GroupedLink {
  kind: 'relation' | 'lineage';
  from: NodeRef;
  to: NodeRef;
  count: number;
  /** Pontas da rota (`a` sai de `from`, `b` chega em `to`) e o lado de cada uma (-1 esquerda, 1 direita). */
  ax: number;
  ay: number;
  bx: number;
  by: number;
  sa: number;
  sb: number;
  points: WorldPoint[];
  svg_path: string;
  /** Onde desenhar o contador (meio da rota). */
  label_pos: WorldPoint;
  color?: string | null;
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

/** Aresta de linhagem (`Dep`) roteada; `sb` é o lado de chegada (-1 esquerda, 1 direita). */
export interface RoutedLineageEdge {
  upstream_table: string;
  upstream_column?: string | null;
  downstream_table: string;
  downstream_column?: string | null;
  color?: string | null;
  bx: number;
  by: number;
  sb: number;
  svg_path: string;
}

/** Retorno de `Session.compute_scene` / `compute_scene`. */
export interface SceneGeometry {
  positions: Record<string, WorldPoint>;
  tables: TableVisual[];
  enums?: EnumVisual[];
  groups: GroupBox[];
  edges: RoutedEdge[];
  lineage_edges?: RoutedLineageEdge[];
  /** Blocos dos grupos recolhidos (ausente = nenhum). */
  blocks?: GroupBlock[];
  /** Ligações que tocam um bloco (ausente = nenhuma). */
  grouped_links?: GroupedLink[];
}

/** Sessão Wasm: analisa uma vez por versão do texto e reaproveita na cena. */
export interface SceneSession {
  analyze(source: string): SceneAnalysis;
  compute_scene(source: string, positions: Record<string, WorldPoint> | null | undefined): SceneGeometry;
  /** Só as arestas, sem reparse: barato o bastante para rodar a cada quadro do arrasto. */
  route_edges(positions: Record<string, WorldPoint>): RoutedEdge[];
  route_lineage_edges?(positions: Record<string, WorldPoint>): RoutedLineageEdge[];
  /**
   * Nível de detalhe por tabela qualificada (`keys` | `header`; `full` = ausente). Vale para as próximas
   * chamadas de `compute_scene`/`route_edges`/`route_lineage_edges` da sessão, sem reanalisar.
   */
  set_detail(config: { default?: string; tables?: Record<string, string> }): void;
  /** Grupos recolhidos (por nome): vale para as próximas cenas e rotas da sessão. */
  set_collapsed_groups?(groups: string[]): void;
  /** Ligações agrupadas para `positions`, sem reparse (arrasto). */
  route_grouped_links?(positions: Record<string, WorldPoint>): GroupedLink[];
  /** Auto-layout com cada grupo recolhido como um nó do tamanho do bloco (D7). */
  auto_layout?(source: string, positions: Record<string, WorldPoint> | null): { positions: Record<string, WorldPoint> };
  /** Desloca todas as tabelas do grupo por `(dx, dy)` (arrasto do bloco, D4). */
  translate_group?(positions: Record<string, WorldPoint>, group: string, dx: number, dy: number): Record<string, WorldPoint>;
  free(): void;
}

/** O que o `dbml-wasm.bundle.js` expõe em `window.DbModelingParser` e o renderer consome. */
export interface SnapGuide {
  axis: 'vertical' | 'horizontal';
  coord: number;
  start: number;
  end: number;
}

export interface SnapOptions {
  smart_guides?: boolean;
  grid_snap?: boolean;
  grid_step?: number;
  threshold?: number;
}

export interface SnapResult {
  x: number;
  y: number;
  guides: SnapGuide[];
}

/** Resposta de `fk_target`: destino inferido pelo nome, escolha entre candidatas ou nada a oferecer. */
export type FkTargetResult =
  | { kind: 'inferred'; table: string; column: string }
  | { kind: 'ambiguous'; candidates: string[] }
  | { kind: 'unavailable' };

export interface DbmParser {
  layout_metrics(): LayoutMetrics;
  table_colors(): string[];
  /** Comando semântico (`{ action, payload }`) -> patch textual mínimo. */
  apply_command(source: string, command: unknown): TextPatch;
  query_records?(source: string, table: string, offset: number, limit: number): RecordsPage | null;
  /** Destino da FK de `table.column` sem chutar a primeira tabela (issue 239). */
  fk_target?(source: string, table: string, column: string): FkTargetResult;
  /** DBML das tabelas `names` (com as relações entre elas) para a área de transferência; `undefined` se nenhuma existe. */
  copy_tables(source: string, names: string[]): string | undefined;
  /** Alinha ou distribui cartões; devolve o canto superior esquerdo de cada um, na mesma ordem. */
  arrange_cards(cards: Rect[], how: string): WorldPoint[];
  snap_drag_rect?(moving: Rect, others: Rect[], options?: SnapOptions): SnapResult;
  /** Deslocamento (x e y) das cópias dos cartões `sources` que não cai sobre nenhum cartão de `taken`. */
  copy_offset(sources: WorldPoint[], taken: WorldPoint[]): number;
  /** Área livre para um cartão novo (issue 251): `card` traz o ponto desejado e o tamanho; prefere `visible`. */
  find_free_spot?(card: Rect, obstacles: Rect[], visible: Rect | null): WorldPoint;
  Session: new () => SceneSession;
}
