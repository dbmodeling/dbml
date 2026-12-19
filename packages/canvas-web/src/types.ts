/**
 * Definições de tipos canônicos para o Canvas Web do DB Modeling.
 * Espelha fielmente os modelos semânticos das crates `schema` e `dbml-wasm`.
 */

import type { CONNECTIONS_PANE_ID, MIGRATION_DIALECTS, MIGRATION_WARNING } from './constants';
import type {
  ConnectionGroup,
  ConnectionId,
  GroupId,
  SavedConnection,
  SavedConnectionDialect,
  SavedConnectionsWasmApi,
  SavedTlsMode,
} from './saved-types';

export type RefKind = 'ManyToOne' | 'OneToMany' | 'OneToOne' | 'ManyToMany';

export type RefAction = 'no_action' | 'restrict' | 'cascade' | 'set_null' | 'set_default';

export type IndexType = 'b_tree' | 'hash' | 'gin' | 'gist';

export type IndexColumn =
  | { kind: 'column'; value: string }
  | { kind: 'expression'; value: string };

export interface IndexDef {
  columns: IndexColumn[];
  unique: boolean;
  pk: boolean;
  name?: string | null;
  index_type?: IndexType | null;
}

export interface Endpoint {
  schema?: string | null;
  table: string;
  column: string;
}

export interface Ref {
  from: Endpoint;
  to: Endpoint;
  kind: RefKind;
  on_delete?: RefAction | null;
  on_update?: RefAction | null;
}

export type CustomPropertyKind = 'string' | 'number' | 'bool' | 'color';

export interface CustomProperty {
  key: string;
  value: string;
  kind: CustomPropertyKind;
}

export type RecordValueKind = 'number' | 'string' | 'bool' | 'null' | 'expr' | 'enum' | 'empty';

export interface RecordValue {
  raw: string;
  kind: RecordValueKind;
}

export interface RecordsPage {
  columns: string[];
  rows: RecordValue[][];
  /** Fonte DBML exata de cada célula de `rows` (edição no inspector). */
  literals?: string[][];
  total_rows: number;
  offset: number;
  example?: boolean;
}

export interface RoutedLineageEdge {
  upstream_table: string;
  upstream_column?: string | null;
  downstream_table: string;
  downstream_column?: string | null;
  color?: string | null;
  note?: string | null;
  ax: number;
  ay: number;
  bx: number;
  by: number;
  sb: number;
  points: NodeCoordinate[];
  svg_path: string;
}

export interface Column {
  name: string;
  ty: string;
  pk: boolean;
  fk?: boolean;
  not_null: boolean;
  unique: boolean;
  default_value?: string | null;
  check?: string | null;
  note?: string | null;
  origin?: string | null;
  properties?: Record<string, CustomProperty>;
}

export interface Table {
  schema?: string | null;
  name: string;
  columns: Column[];
  color?: string | null;
  indexes?: IndexDef[];
  note?: string | null;
  partials?: string[];
  properties?: Record<string, CustomProperty>;
  record_count?: number;
}

export function qualifiedTableName(t: Pick<Table, 'schema' | 'name'>): string {
  return t.schema ? `${t.schema}.${t.name}` : t.name;
}

export function qualifiedEndpointTable(e: Pick<Endpoint, 'schema' | 'table'>): string {
  return e.schema ? `${e.schema}.${e.table}` : e.table;
}

export interface Group {
  name: string;
  tables: string[];
  color?: string | null;
  properties?: Table['properties'];
}

export interface Schema {
  tables: Table[];
  refs: Ref[];
  groups: Group[];
}

export interface Position {
  line: number;
  character: number;
}

export interface Range {
  start: Position;
  end: Position;
}

export interface Diagnostic {
  range: Range;
  severity: 'error' | 'warning' | 'info';
  message: string;
  line?: number;
  byte_offset?: number;
}

export interface TextPatch {
  range: Range;
  byte_start: number;
  byte_end: number;
  new_text: string;
  expected_source?: string;
  expected_file?: string;
  /** Versão do documento em que o patch foi calculado; preenchida pelo transporte, nunca pelo Workbench. */
  base_version?: number;
  updated_source?: string;
  created_table?: string;
  /** Tabelas criadas por `paste_tables`/`duplicate_tables`: `[origem, novo]`. */
  created_tables?: [string, string][];
  created_column?: [string, string];
  renamed_table?: [string, string];
  created_enum?: string;
  renamed_enum?: [string, string];
  should_relayout?: boolean;
}

export interface NodeCoordinate {
  x: number;
  y: number;
}

export interface RoutedEdge {
  from_table: string;
  from_col: string;
  to_table: string;
  to_col: string;
  ax: number;
  ay: number;
  bx: number;
  by: number;
  sa: number;
  sb: number;
  points: NodeCoordinate[];
  svg_path: string;
  /** Sem estilo: curva automática, ou rota que desvia dos outros cartões (Wasm). */
  auto_path?: string;
  auto_mid?: NodeCoordinate;
  start_label: string;
  start_label_pos: NodeCoordinate;
  end_label: string;
  end_label_pos: NodeCoordinate;
  cardinality: string;
}

export interface GroupBox {
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
  count: number;
  tables: string[];
}

export interface TableVisual {
  name: string;
  schema?: string | null;
  x: number;
  y: number;
  w: number;
  h: number;
  tint?: string | null;
  group?: string | null;
  fk_columns: string[];
  /** Colunas escondidas pelo nível de detalhe do cartão; ausente = todas visíveis. */
  hidden_columns?: string[];
  /** Grupo recolhido cujo bloco esconde a tabela: a posição vale, mas o cartão não é desenhado. */
  collapsed_in?: string | null;
}

/** Bloco de um grupo recolhido: no canto superior esquerdo das tabelas escondidas, tamanho fixo. */
export interface GroupBlock {
  group: string;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Cor resolvida (`#rrggbb`). */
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

/**
 * Ligação que toca um bloco: as relações (ou a linhagem) do mesmo par de nós viram uma só, com
 * `count` como contador (mostrado só acima de 1). Sem cardinalidade e não editável.
 */
export interface GroupedLink {
  kind: 'relation' | 'lineage';
  from: NodeRef;
  to: NodeRef;
  count: number;
  ax: number;
  ay: number;
  bx: number;
  by: number;
  sa: number;
  sb: number;
  points: NodeCoordinate[];
  svg_path: string;
  /** Onde desenhar o contador (meio do comprimento da rota). */
  label_pos: NodeCoordinate;
  /** Cor da primeira declaração de linhagem, se houver. */
  color?: string | null;
}

export interface EnumVisual {
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  values: string[];
  referenced_by: string[];
}

export interface SceneGeometry {
  positions: Record<string, NodeCoordinate>;
  tables: TableVisual[];
  enums?: EnumVisual[];
  groups: GroupBox[];
  edges: RoutedEdge[];
  lineage_edges?: RoutedLineageEdge[];
  /** Blocos dos grupos recolhidos; ausente sem grupos recolhidos. */
  blocks?: GroupBlock[];
  /** Ligações que tocam os blocos; ausente sem grupos recolhidos. */
  grouped_links?: GroupedLink[];
}

export interface EdgeStyle { straight?: boolean; dx?: number; dy?: number }

export function edgeKey(e: Pick<RoutedEdge, 'from_table' | 'from_col' | 'to_table' | 'to_col'>): string {
  return `${e.from_table}.${e.from_col}->${e.to_table}.${e.to_col}`;
}

/** Formato do arquivo sidecar `<schema>.dbml.layout.json` */
export interface SidecarLayout {
  version?: number;
  tables: Record<string, { x: number; y: number }>;
  colors?: Record<string, string>;
  /** Cor e collapse por grupo (`groups[nome] = { color?, collapsed? }`). */
  groups?: Record<string, { color?: string; collapsed?: boolean }>;
  edges?: Record<string, EdgeStyle>;
  /** Linhas de `Dep` visíveis no diagrama; ausente = visíveis. */
  show_lineage?: boolean;
  /** Nível de detalhe do cartão (padrão do diagrama + overrides por tabela); ausente = todas `full`. */
  detail?: CardDetailConfig;
  viewport?: {
    zoom: number;
    pan_x: number;
    pan_y: number;
  };
}

/** Presets de coluna (ids iguais a `ColumnPreset::id` em `crates/core/dbml-edit`). */
export type ColumnPresetId = 'uuid_pk' | 'bigint_pk' | 'timestamps' | 'soft_delete';

/** Comandos semânticos emitidos pela UI (idênticos ao enum `Command` em `crates/dbml-wasm/src/types.rs`) */
/** Nível de detalhe do cartão de tabela (espelha `schema::DetailLevel`). */
export type CardDetail = 'full' | 'keys_only' | 'collapsed';
/** Configuração canônica de detalhe no sidecar (espelha `schema::DetailConfig`). */
export interface CardDetailConfig {
  default?: CardDetail;
  tables?: Record<string, CardDetail>;
}

/** Linha-guia temporária de alinhamento emitida por `snap_drag_rect`. */
export interface SnapGuide {
  axis: 'vertical' | 'horizontal';
  coord: number;
  start: number;
  end: number;
}

/** Opções de `snap_drag_rect` (espelha `layout::SnapOptions`). */
export interface SnapOptions {
  smart_guides?: boolean;
  grid_snap?: boolean;
  grid_step?: number;
  threshold?: number;
}

/** Resultado de `snap_drag_rect`. */
export interface SnapResult {
  x: number;
  y: number;
  guides: SnapGuide[];
}

/** Como `arrange_cards` alinha/distribui (espelha `layout::Arrange`). */
export type ArrangeHow =
  | 'left' | 'center_x' | 'right' | 'top' | 'center_y' | 'bottom' | 'distribute_x' | 'distribute_y';

export type Command =
  | { action: 'add_table'; payload: { name?: string } }
  | { action: 'delete_table'; payload: { name: string } }
  | { action: 'delete_tables'; payload: { names: string[] } }
  | { action: 'rename_table'; payload: { old_name: string; new_name: string } }
  | { action: 'add_column'; payload: { table: string; name?: string; ty?: string } }
  | { action: 'add_column_preset'; payload: { table: string; preset: ColumnPresetId } }
  | { action: 'delete_column'; payload: { table: string; column: string } }
  | { action: 'rename_column'; payload: { table: string; old_name: string; new_name: string } }
  | { action: 'set_column_type'; payload: { table: string; column: string; ty: string } }
  | { action: 'set_column_flag'; payload: { table: string; column: string; flag: string; value: boolean } }
  | { action: 'add_fk_ref'; payload: { table: string; column: string; to_table: string } }
  | { action: 'add_ref'; payload: { from_table: string; from_col?: string; to_table: string; to_col?: string } }
  | { action: 'delete_ref'; payload: { from_table: string; from_col: string; to_table: string; to_col: string } }
  | { action: 'create_junction_table'; payload: { left_table: string; right_table: string; junction_name?: string } }
  | {
      action: 'update_ref';
      payload: {
        from_table: string;
        from_col: string;
        to_table: string;
        to_col: string;
        kind: RefKind;
        on_delete?: RefAction | null;
        on_update?: RefAction | null;
      };
    }
  | { action: 'group_tables'; payload: { name?: string; tables: string[] } }
  | { action: 'ungroup_table'; payload: { table: string } }
  | { action: 'ungroup_tables'; payload: { tables: string[] } }
  | { action: 'set_table_color'; payload: { table: string; color?: string | null } }
  | { action: 'set_table_note'; payload: { table: string; note?: string | null } }
  | { action: 'set_column_note'; payload: { table: string; column: string; note?: string | null } }
  | { action: 'add_enum'; payload: { name?: string } }
  | { action: 'delete_enum'; payload: { name: string } }
  | { action: 'rename_enum'; payload: { old_name: string; new_name: string } }
  | { action: 'add_enum_value'; payload: { enum_name: string; value?: string } }
  | { action: 'delete_enum_value'; payload: { enum_name: string; value: string } }
  | { action: 'rename_enum_value'; payload: { enum_name: string; old_value: string; new_value: string } }
  | { action: 'reorder_enum_value'; payload: { enum_name: string; value: string; up: boolean } }
  | { action: 'paste_tables'; payload: { dbml: string } }
  | { action: 'duplicate_tables'; payload: { names: string[] } }
  | { action: 'move_column'; payload: { table: string; column: string; delta: number } }
  | { action: 'set_column_default'; payload: { table: string; column: string; default_value?: string | null } }
  | { action: 'set_column_check'; payload: { table: string; column: string; check?: string | null } }
  | { action: 'add_index'; payload: { table: string; index: IndexDef } }
  | { action: 'update_index'; payload: { table: string; index_idx: number; index: IndexDef } }
  | { action: 'delete_index'; payload: { table: string; index_idx: number } }
  | { action: 'delete_inherited_column'; payload: { table: string; column: string; from_partial: boolean } }
  | { action: 'add_record_row'; payload: { table: string; columns?: string[]; values: string[] } }
  | { action: 'update_record_row'; payload: { table: string; row_index: number; values: string[] } }
  | { action: 'delete_record_row'; payload: { table: string; row_index: number } }
  | { action: 'update_record_cell'; payload: { table: string; row_index: number; column_index: number; input: string } }
  | { action: 'add_custom_property'; payload: PropertyOwner }
  | { action: 'rename_custom_property'; payload: PropertyOwner & { old_key: string; new_key: string } }
  | { action: 'set_custom_property'; payload: PropertyOwner & { key: string; value?: string | null } };

/** Dono de uma propriedade customizada (D13). */
export interface PropertyOwner {
  target_kind: 'table' | 'column' | 'group';
  target: string;
  column?: string;
}

export interface WorkspaceFileEntry {
  name: string;
  path: string;
  active?: boolean;
}

export interface SessionSnapshot {
  pane?: 'files' | 'schema' | 'problems' | typeof CONNECTIONS_PANE_ID;
  editorOpen?: boolean;
  zoom?: number;
  pan?: { x: number; y: number };
  selection?: string[];
  selectedEnum?: string | null;
  savedAt?: number;
}

/** Política de TLS para introspecção de banco remoto. */
export type TlsMode = 'auto' | 'verify' | 'require' | 'disable';

/** Interface unificada de comunicação com o hospedeiro (VS Code Webview ou CLI WebSocket) */
/** Campos do modal "Connect to Database" (iguais a `IntrospectRequest` em `crates/cli`). */
export interface IntrospectRequest {
  dialect: 'postgres' | 'mysql' | 'sqlserver' | 'sqlite';
  host: string;
  port: number | null;
  database: string;
  user: string;
  password: string;
  path: string;
  trust_server_certificate: boolean;
  tls?: TlsMode;
  schemas: string[];
  /** Mantém no DBML os nomes reais das constraints, para comparar com o modelo. */
  constraint_names?: boolean;
}

/** Códigos estáveis de falha de `parse_connection_url` (Wasm); a UI traduz por chave. */
export type ConnectionUrlErrorCode =
  | 'empty'
  | 'unknown_scheme'
  | 'unsupported_engine'
  | 'malformed'
  | 'missing_host'
  | 'invalid_port';

/** Resultado de `parse_connection_url`: os campos de `IntrospectRequest` mais `password_masked`. */
export interface ParsedConnectionUrl extends IntrospectRequest {
  tls: TlsMode;
  /** A URL trazia o marcador `***`: `password` vem vazio e o campo Senha deve ser mantido. */
  password_masked: boolean;
}

/** Objeto lançado por `parse_connection_url` quando a string não pode ser lida. */
export interface ConnectionUrlError {
  code: ConnectionUrlErrorCode;
  message: string;
}

export interface IntrospectResult {
  dbml: string;
  warnings: string[];
  tables: number;
  /** Schemas do servidor (campo aditivo; ausente em CLI antiga e vazio no SQLite). */
  availableSchemas?: string[];
}

export interface TestConnectionResult {
  server: string;
  schemas: string[];
}

export interface GuideStateMetadata {
  onboardingDone: boolean;
  lastSeenVersion: string | null;
}

export interface DocumentMetadata {
  title?: string;
  files?: WorkspaceFileEntry[];
  session?: SessionSnapshot;
  guideState?: GuideStateMetadata;
  documentId?: string;
  saved?: boolean;
  savedSource?: string;
  autosave?: boolean;
  /** Versão do texto no host (contador monotônico); o transporte a devolve como `base_version` nos patches. */
  version?: number;
  /** `true` quando o host abriu uma pasta sem nenhum arquivo `.dbml` (documento vazio em memória). */
  emptyWorkspace?: boolean;
}

/** `connecting`: tentando (re)conectar; `online`: canal aberto; `offline`: caiu, aguardando nova tentativa. */
export type ConnectionState = 'connecting' | 'online' | 'offline';

/** Código de erro de `git_base_result` (ver `GIT_BASE_ERROR` em `constants.ts`). */
export type GitBaseErrorCode =
  | 'git_unavailable'
  | 'not_a_repo'
  | 'no_commits'
  | 'untracked'
  | 'not_utf8'
  | 'other';

/** Versão base do modo Comparar: o arquivo aberto no `HEAD` do git (ou o motivo de não haver). */
export type GitBaseResult =
  | { ok: true; source: string }
  | { ok: false; code: GitBaseErrorCode; message: string };

import type { AgentCommand, AgentEvent } from './acp-protocol';

/** Pedido de introspecção por conexão salva (`connection_id` sem campos de destino). */
export interface IntrospectByIdRequest {
  connection_id: ConnectionId;
  schemas?: string[];
  constraint_names?: boolean;
}

/** Corpo aceito por `POST /api/introspect` e `/api/introspect/test`. */
export type IntrospectPayload = IntrospectRequest | IntrospectByIdRequest;

/** Snapshot de conexões salvas retornado pela CLI `/api/connections`. */
export interface ConnectionsSnapshot {
  version: number;
  groups: ConnectionGroup[];
  connections: SavedConnection[];
  keychain_available: boolean;
}

/** Resposta de mutação de conexão em `/api/connections`. */
export interface ConnectionMutationResponse extends ConnectionsSnapshot {
  connection: SavedConnection;
}

/** Resposta de remoção de conexão em `DELETE /api/connections/{id}`. */
export interface ConnectionDeleteResponse extends ConnectionsSnapshot {
  deleted: ConnectionId;
}

/** Resposta de mutação de grupo em `/api/connections/groups`. */
export interface GroupMutationResponse extends ConnectionsSnapshot {
  group: ConnectionGroup;
}

/** Resposta de remoção de grupo em `DELETE /api/connections/groups/{id}`. */
export interface GroupDeleteResponse extends ConnectionsSnapshot {
  deleted: GroupId;
}

/** Pedido de criação de conexão salva (`POST /api/connections`). */
export interface CreateSavedConnectionRequest {
  name: string;
  group?: GroupId | null;
  dialect: SavedConnectionDialect;
  host: string;
  port: number | null;
  database: string;
  user: string;
  path: string;
  schemas: string[];
  tls: SavedTlsMode;
  trust_server_certificate: boolean;
  password?: string;
  save_password?: boolean;
}

/** Pedido de atualização de conexão salva (`PATCH /api/connections/{id}`). */
export interface UpdateSavedConnectionRequest {
  name?: string;
  group?: GroupId | null;
  dialect?: SavedConnectionDialect;
  host?: string;
  port?: number | null;
  database?: string;
  user?: string;
  path?: string;
  schemas?: string[];
  tls?: SavedTlsMode;
  trust_server_certificate?: boolean;
  password?: string;
  clear_password?: boolean;
  password_saved?: boolean;
}

/** Erro HTTP estruturado das APIs `/api/connections*` e `/api/introspect*`. */
export interface ConnectionsApiError extends Error {
  status: number;
  code?: string;
  connection_id?: string;
}

export interface HostTransport {
  checkDatabaseSupport?(): Promise<void>;
  /**
   * Modo Comparar: conteúdo do documento ativo no `HEAD` do git. Somente leitura. Falhas esperadas
   * (sem git, sem repositório, arquivo novo) voltam como `{ ok: false }`; só erro de canal rejeita.
   */
  requestGitBase?(documentId?: string): Promise<GitBaseResult>;
  /** Só confere as credenciais e lista os schemas (sem ler tabelas). */
  testConnection?(req: IntrospectPayload, signal?: AbortSignal): Promise<TestConnectionResult>;
  /** Lê o catálogo de um banco (somente leitura) e devolve DBML; ausente quando o host não suporta. */
  introspect?(req: IntrospectPayload, signal?: AbortSignal): Promise<IntrospectResult>;
  /** API de conexões salvas (`/api/connections*`, apenas em host loopback local). */
  listConnections?(): Promise<ConnectionsSnapshot>;
  createConnection?(req: CreateSavedConnectionRequest): Promise<ConnectionMutationResponse>;
  updateConnection?(id: ConnectionId, expectedRev: number, req: UpdateSavedConnectionRequest): Promise<ConnectionMutationResponse>;
  deleteConnection?(id: ConnectionId, expectedRev: number): Promise<ConnectionDeleteResponse>;
  restoreConnection?(id: ConnectionId): Promise<ConnectionMutationResponse>;
  createConnectionGroup?(name: string): Promise<GroupMutationResponse>;
  updateConnectionGroup?(
    id: GroupId,
    expectedRev: number,
    req: { name?: string; collapsed?: boolean }
  ): Promise<GroupMutationResponse>;
  deleteConnectionGroup?(id: GroupId, expectedRev: number): Promise<GroupDeleteResponse>;
  onConnectionsChanged?(callback: () => void): void;
  sendPatch(patch: TextPatch): Promise<void>;
  saveDocument?(source: string, documentId?: string): Promise<void>;
  saveLayout(layout: SidecarLayout, documentId?: string): Promise<void>;
  exportFile?(filename: string, content: string, isBinary: boolean): Promise<void>;
  openFile?(path: string): Promise<void>;
  createNewFile?(): Promise<void>;
  saveSession?(session: SessionSnapshot): void;
  getSession?(): SessionSnapshot | null;
  saveGuideState?(state: GuideStateMetadata): void;
  onDocumentUpdated(
    callback: (
      source: string,
      layout?: SidecarLayout,
      meta?: DocumentMetadata
    ) => void
  ): void;
  onWorkspaceFilesUpdated?(
    callback: (files: WorkspaceFileEntry[], activeTitle?: string) => void
  ): void;
  onFileChangedExternally?(callback: (newSource: string, documentId?: string) => void): void;
  sendAcpCommand?(command: AgentCommand): void;
  onAcpEvent?(callback: (event: AgentEvent) => void): void;
  onError?(callback: (diagnostics: Diagnostic[]) => void): void;
  /** Estado do canal com o host; só transportes que podem cair (WebSocket) o emitem. */
  onConnectionChange?(callback: (state: ConnectionState) => void): void;
  /** Libera sockets, timers e listeners do transporte; ele não deve ser usado depois. */
  close?(): void;
  /** Publica os diagnósticos do Wasm no host (ex.: aba Problems do VS Code). */
  sendDiagnostics?(diagnostics: Diagnostic[]): void;
}

/**
 * Sessão Wasm (`dbml_wasm::session::Session`): analisa o DBML uma vez por versão de texto e
 * roteia arestas sem reparse. Chame `free()` ao descartar.
 */
export interface WasmSession {
  /** Igual a `parse_and_analyze`; reanalisa só se `source` mudou. */
  analyze(source: string): { schema: Schema; diagnostics: Diagnostic[]; enums?: string[] };
  /** Igual a `compute_scene`, reaproveitando a análise da versão atual do texto. */
  compute_scene(source: string, positions: Record<string, NodeCoordinate>): SceneGeometry;
  /** Só as arestas roteadas para `positions` (sem reparse): barato por quadro de arrasto. */
  route_edges(positions: Record<string, NodeCoordinate>): RoutedEdge[];
  /** Como `route_edges`, para a linhagem (`Dep`). */
  route_lineage_edges?(positions: Record<string, NodeCoordinate>): RoutedLineageEdge[];
  /** Nível de detalhe por tabela (`{tabela: 'keys'|'header'}`): vale para a cena e as rotas seguintes, sem reanalisar. */
  set_detail?(config: CardDetailConfig): void;
  /**
   * Grupos recolhidos (nomes de `TableGroup`): valem para a cena, as rotas e o auto-layout seguintes,
   * sem reanalisar. Nome inexistente é ignorado e `[]` expande tudo. O estado salvo é do sidecar.
   */
  set_collapsed_groups?(groups: string[]): void;
  /** Como `compute_scene`, mas com todos os grupos expandidos e sem mexer na sessão (Modo Comparar). */
  compute_scene_expanded?(source: string, positions: Record<string, NodeCoordinate>): SceneGeometry;
  /** Ligações agrupadas dos blocos para `positions` (sem reparse): barato por quadro de arrasto. */
  route_grouped_links?(positions: Record<string, NodeCoordinate>): GroupedLink[];
  /** Auto-layout com os grupos recolhidos como blocos; `positions` guia o arranjo interno deles. */
  auto_layout?(source: string, positions: Record<string, NodeCoordinate>): { positions: Record<string, NodeCoordinate> };
  /** Posições com as tabelas de `group` deslocadas por `(dx, dy)`: arrasto do bloco. */
  translate_group?(positions: Record<string, NodeCoordinate>, group: string, dx: number, dy: number): Record<string, NodeCoordinate>;
  /** Quantas análises completas a sessão fez. */
  readonly analysis_count: number;
  free(): void;
}

/** Valor de enum (`schema::EnumValue`). */
export interface EnumValueDef {
  name: string;
  note?: string | null;
}

/** Definição de enum (`schema::EnumDef`). */
export interface EnumDef {
  schema?: string | null;
  name: string;
  values: EnumValueDef[];
}

/** Mudança por chave (`schema::diff::Change`): adicionada, removida ou modificada. */
export type DiffChange<T> =
  | { kind: 'added'; value: T }
  | { kind: 'removed'; value: T }
  | { kind: 'modified'; value: { before: T; after: T } };

/** Propriedades de nível de tabela comparadas pelo diff. */
export interface DiffTableProps {
  color?: string | null;
  alias?: string | null;
  note?: string | null;
}

/** Tabela presente em base e head com diferenças internas. */
export interface DiffTableModified {
  schema?: string | null;
  name: string;
  props?: { before: DiffTableProps; after: DiffTableProps } | null;
  columns: DiffChange<Column>[];
  indexes: DiffChange<IndexDef>[];
}

export type DiffTableChange =
  | { kind: 'added'; value: Table }
  | { kind: 'removed'; value: Table }
  | { kind: 'modified'; value: DiffTableModified };

/** Enum presente em base e head com valores diferentes. */
export interface DiffEnumModified {
  schema?: string | null;
  name: string;
  values: DiffChange<EnumValueDef>[];
}

export type DiffEnumChange =
  | { kind: 'added'; value: EnumDef }
  | { kind: 'removed'; value: EnumDef }
  | { kind: 'modified'; value: DiffEnumModified };

/** Diff estrutural entre dois schemas (`schema::SchemaDiff`). */
export interface SchemaDiff {
  tables: DiffTableChange[];
  enums: DiffEnumChange[];
  refs: DiffChange<Ref>[];
  /** Dados de exemplo alterados: informativo, fora do resumo estrutural. */
  records?: DiffRecordsChange[];
}

/** `schema::RecordsChange`. */
export interface DiffRecordsChange {
  schema?: string | null;
  name: string;
  before_rows: number;
  after_rows: number;
}

/** Contagens agregadas de mudanças atômicas (`schema::DiffSummary`). */
export interface DiffSummary {
  added: number;
  removed: number;
  modified: number;
}

export type SqlDialectId = (typeof MIGRATION_DIALECTS)[number]['id'];
export type MigrationWarningCode = (typeof MIGRATION_WARNING)[keyof typeof MIGRATION_WARNING];

/** Pedido de `migration_sql`. */
export interface MigrationRequest {
  base: string;
  head: string;
  dialect: SqlDialectId;
  renames: string[];
  /** `base` veio de um banco, com os nomes reais das constraints. */
  database: boolean;
  schemas: string[];
}

export interface MigrationWarning {
  code: MigrationWarningCode;
  /** Objeto atingido ou, numa possível renomeação, a dica `antigo=novo`. */
  target: string;
  destructive: boolean;
}

/** Retorno de `migration_sql`; os scripts ficam vazios quando nada muda no banco. */
export interface MigrationResult {
  up: string;
  down: string;
  warnings: MigrationWarning[];
  down_warnings: MigrationWarning[];
}

/** Retorno de `diff_dbml`. */
export interface DiffResult {
  diff: SchemaDiff;
  summary: DiffSummary;
}

/** Superfície do módulo Wasm (`crates/dbml-wasm`) usada pelo workbench. */
export interface WasmApi extends Partial<SavedConnectionsWasmApi> {
  /** Ausente em hosts antigos (ex.: bundle do VS Code): o workbench cai nas funções soltas. */
  Session?: new () => WasmSession;
  /** Reinstancia o módulo Wasm após um trap fatal (#76). */
  reinit?: () => Promise<WasmApi>;
  parse_and_analyze(source: string): { schema: Schema; diagnostics: Diagnostic[]; enums?: string[] };
  compute_scene(source: string, positions: Record<string, NodeCoordinate>): SceneGeometry;
  compute_layout(source: string, options: object): { positions: Record<string, NodeCoordinate> };
  apply_command(source: string, command: Command): TextPatch;
  swap_dbml_lines(source: string, line: number, up: boolean): TextPatch;
  /** DBML das tabelas `names` (com refs, enums e partials que usam) para a área de transferência. */
  copy_tables(source: string, names: string[]): string | undefined;
  /** Nova posição de cada cartão de `cards` (mesma ordem) para a ação de alinhar/distribuir. */
  arrange_cards(cards: { x: number; y: number; w: number; h: number }[], how: ArrangeHow): NodeCoordinate[];
  snap_drag_rect?(
    moving: { x: number; y: number; w: number; h: number },
    others: { x: number; y: number; w: number; h: number }[],
    options?: SnapOptions,
  ): SnapResult;
  /** Deslocamento (x e y) da cópia de `sources` que não cai sobre nenhum cartão de `taken`. */
  copy_offset(sources: NodeCoordinate[], taken: NodeCoordinate[]): number;
  format_dbml(source: string): string;
  export_sql_ddl?(source: string, dialect: string): string;
  export_sql_with_records?(source: string, dialect: string, includeRecords: boolean): string;
  query_records?(source: string, table: string, offset: number, limit: number): RecordsPage | null;
  export_docs_markdown?(source: string, title: string): string;
  export_docs_html?(source: string, title: string, svg: string): string;
  search_schema?(source: string, query: string): unknown;
  import_sql_ddl?(sql: string, dialect: string): unknown;
  /** Modo Insert: FKs podem apontar para tabelas de `existing` (o DBML do documento). */
  import_sql_ddl_into?(sql: string, dialect: string, existing: string): unknown;
  import_conflicts?(source: string, dbml: string): string[];
  /** Lê uma connection string; lança `ConnectionUrlError`. Ausente em bundles antigos. */
  parse_connection_url?(url: string): ParsedConnectionUrl;
  /** Diff estrutural base vs. head; lança string `base|head has DBML errors: ...` se um lado for inválido. */
  diff_dbml?(base_source: string, head_source: string): DiffResult;
  /** Script SQL up/down de `base` para `head`; lança string se a entrada for inválida. */
  migration_sql?(request: MigrationRequest): MigrationResult;
  /** Diff do catálogo de um banco (base) para o modelo (head), tolerante a sinônimos do dialeto. */
  drift_report?(model: string, database: string, dialect: string, schemas: string[]): DiffResult;
  /** Leva o lado do banco de `changes` (parte de um `drift_report`) para o texto do modelo. */
  bring_to_model?(model: string, changes: SchemaDiff): string;
  /** Sugere nome único de tabela associativa para um relacionamento N:N. */
  suggest_junction_name?(source: string, leftTable: string, rightTable: string): string;
  /** Destino da FK de `table.column` sem chutar a primeira tabela (#239). */
  fk_target?(source: string, table: string, column: string): FkTargetResult;
}

/** Resposta de `fk_target`: destino inferido pelo nome, escolha entre candidatas ou nada a oferecer. */
export type FkTargetResult =
  | { kind: 'inferred'; table: string; column: string }
  | { kind: 'ambiguous'; candidates: string[] }
  | { kind: 'unavailable' };
