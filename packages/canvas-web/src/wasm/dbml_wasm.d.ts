/* tslint:disable */
/* eslint-disable */

/**
 * Sessão Wasm: analisa o DBML uma vez por versão de texto e roteia arestas sem reparse.
 *
 * O JS deve chamar `free()` quando descartar a sessão (`Workbench.destroy()`).
 */
export class Session {
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Mesmo retorno de `parse_and_analyze(source)`; reanalisa só se `source` mudou.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     */
    analyze(source: string): any;
    /**
     * Auto-layout (`{ positions }`) com os grupos recolhidos como blocos (D7). `positions` são as
     * posições atuais (guiam o arranjo interno dos grupos recolhidos); não altera nada na sessão.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     */
    auto_layout(source: string, positions_js: any): any;
    /**
     * Mesmo retorno de `compute_scene(source, positions)`, reaproveitando a análise da versão.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     */
    compute_scene(source: string, positions_js: any): any;
    /**
     * Como `compute_scene`, mas com todos os grupos expandidos e sem alterar o estado da sessão:
     * o Modo Comparar nunca esconde diferenças (D9).
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if JSON serialization fails.
     */
    compute_scene_expanded(source: string, positions_js: any): any;
    /**
     * Cria uma sessão vazia.
     */
    constructor();
    /**
     * Arestas roteadas (`RoutedEdge[]`) para `positions`, sem reanalisar. Barato o bastante
     * para rodar a cada quadro do arrasto. Exige `analyze`/`compute_scene` prévio.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if there is no analysed document yet, `positions_js` is not
     * a `{name: {x, y}}` object, or JSON serialization fails.
     */
    route_edges(positions_js: any): any;
    /**
     * Ligações agrupadas (`GroupedLink[]`) que tocam os blocos, para `positions`, sem reanalisar.
     * Exige `analyze`/`compute_scene` prévio.
     *
     * # Errors
     *
     * Same as `route_edges`.
     */
    route_grouped_links(positions_js: any): any;
    /**
     * Arestas de linhagem (`RoutedLineageEdge[]`) para `positions`, nas mesmas condições de
     * `route_edges`.
     *
     * # Errors
     *
     * Same as `route_edges`.
     */
    route_lineage_edges(positions_js: any): any;
    /**
     * Grupos recolhidos (`string[]` com nomes de `TableGroup`): valem para `compute_scene`, as
     * rotas e o auto-layout seguintes, sem reanalisar. Nome inexistente é ignorado; lista vazia
     * expande tudo. O estado salvo (sidecar) é de quem chama.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if `groups_js` is not a list of strings.
     */
    set_collapsed_groups(groups_js: any): void;
    /**
     * Nível de detalhe dos cartões: `{ default?: "full" | "keys_only" | "collapsed", tables?: { tabela: nível } }`
     * (aceita também o formato legado `{ tabela: "keys" | "header" }`). Vale para `compute_scene` e as rotas
     * seguintes, sem reanalisar.
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if `levels_js` cannot be deserialized as a [`DetailConfig`].
     */
    set_detail(levels_js: any): void;
    /**
     * Posições com as tabelas de `group` deslocadas por `(dx, dy)`, para arrastar o bloco de um
     * grupo recolhido (D4).
     *
     * # Errors
     *
     * Returns a [`JsValue`] error if there is no analysed document yet, `positions_js` is not
     * a `{name: {x, y}}` object, or JSON serialization fails.
     */
    translate_group(positions_js: any, group: string, dx: number, dy: number): any;
    /**
     * Número de análises completas feitas por esta sessão (diagnóstico/testes).
     */
    readonly analysis_count: number;
}

/**
 * Aplica um comando semântico e gera o patch textual mínimo com metadados de UI.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if `command_js` cannot be deserialized or serialization fails.
 */
export function apply_command(source: string, command_js: any): any;

/**
 * Applies an [`Op`] to `state_json` and returns `{ state, applied }`.
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_json` or `op_val` is invalid, if `state_json` has a
 * future version, or if `op_val` attempts to save an unsupported dialect.
 */
export function apply_saved_op(state_json: string, op_val: any): any;

/**
 * Alinha ou distribui cartões: recebe `{x, y, w, h}[]` e devolve `{x, y}[]` na mesma ordem.
 *
 * `how`: `left`, `center_x`, `right`, `top`, `center_y`, `bottom`, `distribute_x` ou
 * `distribute_y`.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if `how` is unknown or `cards_js` is not a list of rectangles.
 */
export function arrange_cards(cards_js: any, how: string): any;

/**
 * Leva para o texto do modelo o lado do banco de `changes`, um `SchemaDiff` (ou parte dele)
 * devolvido por [`drift_report`]. Devolve o texto novo, com edições mínimas.
 *
 * # Errors
 *
 * Retorna erro se `changes` não for um `SchemaDiff` ou se o modelo tiver erros de DBML.
 */
export function bring_to_model(model: string, changes: any): string;

/**
 * Executa o algoritmo de auto-layout oficial (`auto_layout_schema`: `layout::layered` ou `layout::clustered`).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 */
export function compute_layout(source: string, _params_js: any): any;

/**
 * Calcula toda a cena geométrica (posições de tabelas, caixas de grupos, FKs, polilinhas ortogonais SVG).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 */
export function compute_scene(source: string, positions_js: any): any;

/**
 * Deslocamento (x e y) das cópias dos cartões em `sources` (`{x, y}[]`) que não cai exatamente
 * sobre nenhum cartão de `taken` (`{x, y}[]`): colar de novo forma uma cascata.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if an argument is not a list of points.
 */
export function copy_offset(sources_js: any, taken_js: any): number;

/**
 * Texto DBML das tabelas `names` para a área de transferência, com as relações entre elas e os
 * enums e `TablePartial`s que usam; `undefined` se nenhuma existe. Cole com `paste_tables`.
 */
export function copy_tables(source: string, names: string[]): string | undefined;

/**
 * Compara dois textos DBML estruturalmente (base vs. head).
 *
 * Retorna `{ diff, summary }`: `diff` é o `SchemaDiff` (`tables`, `enums`, `refs`; cada
 * mudança é `{ kind: "added" | "removed" | "modified", value }`) e `summary` é `{ added, removed, modified }` (`SchemaDiff::summary`). Itens casados por nome, sem
 * heurística de rename.
 *
 * # Errors
 *
 * Retorna erro com prefixo `base` ou `head` se o respectivo texto tiver diagnósticos de
 * severidade erro, ou se a serialização falhar.
 */
export function diff_dbml(base_source: string, head_source: string): any;

/**
 * Compara o modelo com o catálogo de um banco (`dbml import --url ... --constraint-names`).
 *
 * Mesmo formato de [`diff_dbml`], do banco (base) para o modelo (head): `added` só existe no
 * modelo, e `removed`, só no banco. Sem `schemas`, valem os schemas que o modelo usa.
 *
 * # Errors
 *
 * Retorna erro com prefixo `base` (banco) ou `head` (modelo) se o texto tiver erros.
 */
export function drift_report(model: string, database: string, dialect: string, schemas: string[]): any;

/**
 * Exports DBML `source` to a self-contained static HTML documentation page.
 *
 * When `svg` is empty, an SVG diagram is rendered automatically from the auto-layout scene.
 */
export function export_docs_html(source: string, title: string, svg: string): string;

/**
 * Exports DBML `source` to structured Markdown documentation (table index, Mermaid ER diagram,
 * columns, indexes, relationships, enums, and notes).
 */
export function export_docs_markdown(source: string, title: string): string;

/**
 * Exports DBML `source` to SQL DDL for the requested `dialect`
 * (`postgres`, `mysql`, `sqlite`, `sqlserver`/`mssql`, `oracle`).
 *
 * # Errors
 *
 * Returns an error if `dialect` is not recognized.
 */
export function export_sql_ddl(source: string, dialect: string): string;

/**
 * Exports SQL DDL for `dialect`, optionally appending `INSERT` seed statements for non-`[example]`
 * `Records` blocks (D8).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if `dialect` is unknown or `source` has errors.
 */
export function export_sql_with_records(source: string, dialect: string, include_records: boolean): string;

/**
 * Finds an existing saved connection matching `candidate_val`, or `null` if none matches.
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_val` or `candidate_val` cannot be deserialized, or if
 * serialization fails.
 */
export function find_duplicate_connection(state_val: any, candidate_val: any): any;

/**
 * Lugar livre para um cartão novo (#230/#251): `card` (`{x, y, w, h}`) traz o ponto desejado e o
 * tamanho; o resultado (`{x, y}`) não encosta em nenhum de `obstacles` (`{x, y, w, h}[]`) e fica,
 * se der, inteiro dentro de `visible` (`{x, y, w, h}` ou `null`). Ver [`layout::find_free_spot`].
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if any argument fails deserialization.
 */
export function find_free_spot(card_js: any, obstacles_js: any, visible_js: any): any;

/**
 * Destino da FK de `table.column`: `{ kind: 'inferred' | 'ambiguous' | 'unavailable', ... }`.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if serialization fails.
 */
export function fk_target(source: string, table: string, column: string): any;

/**
 * Executa a formatação canônica de código do documento DBML.
 */
export function format_dbml(source: string): string;

/**
 * Returns `true` when another connection in `group_id` already uses `name` (case-insensitive, trimmed).
 *
 * # Errors
 *
 * Throws `{ code, message }` (`deserialize_error`) if `state_val` cannot be deserialized.
 */
export function has_connection_name_clash(state_val: any, name: string, group_id?: string | null, exclude_id?: string | null): boolean;

/**
 * Identifies DBML objects that conflict with an import in append mode.
 */
export function import_conflicts(existing: string, incoming: string): string[];

/**
 * Imports SQL DDL written for `dialect` (`postgres`, `mysql`, `sqlite`) into DBML.
 *
 * Returns `{ dbml, warnings: [{ line, column, message }] }`. Unsupported or malformed
 * statements never fail the call; they are reported in `warnings`.
 *
 * # Errors
 *
 * Returns an error if `dialect` is not recognized or serialization fails.
 */
export function import_sql_ddl(sql: string, dialect: string): any;

/**
 * Like [`import_sql_ddl`], for the Insert mode: foreign keys may also reference the tables of
 * `existing` (the DBML of the open document), which are never emitted.
 *
 * # Errors
 *
 * Returns an error if `dialect` is not recognized or serialization fails.
 */
export function import_sql_ddl_into(sql: string, dialect: string, existing: string): any;

/**
 * Instala o hook de pânico para imprimir a mensagem e localização no `console.error`
 * em vez de falhar silenciosamente com `RuntimeError: unreachable` (#76).
 */
export function install_panic_hook(): void;

/**
 * Métricas de geometria: `{card_w, header_h, row_h, group_pad, card_footer_h, row_top_offset,
 * enum_columns, enum_gap_x, enum_base_gap, route_gap, corner_radius}` (px de mundo).
 *
 * # Errors
 *
 * Devolve um erro [`JsValue`] se a serialização JSON falhar.
 */
export function layout_metrics(): any;

/**
 * Migrates a legacy VS Code connection string into `{ connection, password }` without storing any
 * password inside `connection`.
 *
 * # Errors
 *
 * Throws `{ code, message }` (`unsupported_dialect`, `invalid_id`, `dialect_mismatch`, or a URL
 * error code). Error messages never contain any password.
 */
export function migrate_legacy_connection(dialect: string, connection_string: string, id: string, name?: string | null): any;

/**
 * Gera o script SQL (up e down) que leva `base` a `head`, com os avisos à parte.
 *
 * Recebe um `MigrationRequest` e devolve um `MigrationResult`.
 *
 * # Errors
 *
 * Lança uma string se um dos lados tiver erros, se o dialeto ou uma dica de renomeação forem
 * inválidos, ou se a serialização falhar.
 */
export function migration_sql(request: any): any;

/**
 * Analisa o código-fonte DBML e devolve a projeção semântica (`Schema`), diagnósticos e `Enum`s.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 */
export function parse_and_analyze(source: string): any;

/**
 * Lê uma string de conexão (`postgres://user:senha@host:porta/banco?sslmode=...`, `sqlite:caminho`
 * ou um caminho puro) e devolve os campos do formulário "Conectar ao banco".
 *
 * Sucesso: os campos de `IntrospectRequest` (`dialect`, `host`, `port`, `database`, `user`,
 * `password`, `path`, `trust_server_certificate`, `tls`, `schemas`) mais `password_masked`
 * (verdadeiro quando a senha da URL é o marcador `***`; então `password` vem vazio e o campo
 * Senha deve ser mantido). Falha: lança `{ code, message }` com `code` estável
 * (`empty`, `unknown_scheme`, `unsupported_engine`, `malformed`, `missing_host`,
 * `invalid_port`).
 *
 * # Errors
 *
 * Lança o objeto `{ code, message }` descrito acima, ou um erro de serialização.
 */
export function parse_connection_url(url: string): any;

/**
 * Parses a `connections.json` payload into a [`SavedConnections`] object.
 *
 * # Errors
 *
 * Throws `{ code, message }` (`malformed_json`, `future_version`, or `serialize_error`).
 */
export function parse_saved_connections(json: string): any;

/**
 * Queries a paginated slice of `Records` rows for `table` on demand (D6).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 */
export function query_records(source: string, table: string, offset: number, limit: number): any;

/**
 * Arestas roteadas (`RoutedEdge[]`: `points`, `svg_path`, `auto_path`, rótulos) para o `source`
 * e as posições `{nome: {x, y}}`. Tabelas ausentes usam o auto-layout.
 *
 * # Errors
 *
 * Devolve um erro [`JsValue`] se `positions_js` não for um objeto `{nome: {x, y}}` ou se a
 * serialização falhar.
 */
export function route_edges(source: string, positions_js: any): any;

/**
 * Searches saved connections by name, host, database, SQLite path, or group name (case-insensitive).
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_val` cannot be deserialized or serialization fails.
 */
export function search_saved_connections(state_val: any, query: string): any;

/**
 * Searches tables, columns (names and types), and enums in `source`.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 */
export function search_schema(source: string, query: string): any;

/**
 * Computes smart-guide and optional grid snapping for a dragged bounding rect (`{x, y, w, h}`)
 * against non-dragged `others` (`{x, y, w, h}[]`).
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if any argument fails deserialization.
 */
export function snap_drag_rect(moving_js: any, others_js: any, options_js: any): any;

/**
 * Returns groups and ungrouped connections sorted in natural alphabetical order (ungrouped last).
 *
 * # Errors
 *
 * Throws `{ code, message }` if `state_val` cannot be deserialized or serialization fails.
 */
export function sorted_saved_connections_view(state_val: any): any;

/**
 * Suggests a default display name (`user@host/db` or SQLite file name) for a connection candidate.
 *
 * # Errors
 *
 * Throws `{ code, message }` (`deserialize_error`) if `conn_val` is not a valid candidate object.
 */
export function suggest_connection_name(conn_val: any): string;

/**
 * Sugere um nome único de tabela associativa para um relacionamento N:N entre duas tabelas.
 */
export function suggest_junction_name(source: string, left_table: string, right_table: string): string;

/**
 * Move uma linha para cima ou para baixo (`Alt+Up` / `Alt+Down`) preservando terminadores CRLF/LF.
 *
 * # Errors
 *
 * Returns a [`JsValue`] error if JSON serialization fails.
 */
export function swap_dbml_lines(source: string, line: number, up: boolean): any;

/**
 * Paleta canônica de cores de tabelas/grupos como `string[]` de hex (`#rrggbb`).
 */
export function table_colors(): string[];

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_session_free: (a: number, b: number) => void;
    readonly apply_command: (a: number, b: number, c: any) => [number, number, number];
    readonly apply_saved_op: (a: number, b: number, c: any) => [number, number, number];
    readonly arrange_cards: (a: any, b: number, c: number) => [number, number, number];
    readonly bring_to_model: (a: number, b: number, c: any) => [number, number, number, number];
    readonly compute_layout: (a: number, b: number, c: any) => [number, number, number];
    readonly compute_scene: (a: number, b: number, c: any) => [number, number, number];
    readonly copy_offset: (a: any, b: any) => [number, number, number];
    readonly copy_tables: (a: number, b: number, c: number, d: number) => [number, number];
    readonly diff_dbml: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly drift_report: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number];
    readonly export_docs_html: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number];
    readonly export_docs_markdown: (a: number, b: number, c: number, d: number) => [number, number];
    readonly export_sql_ddl: (a: number, b: number, c: number, d: number) => [number, number, number, number];
    readonly export_sql_with_records: (a: number, b: number, c: number, d: number, e: number) => [number, number, number, number];
    readonly find_duplicate_connection: (a: any, b: any) => [number, number, number];
    readonly find_free_spot: (a: any, b: any, c: any) => [number, number, number];
    readonly fk_target: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly format_dbml: (a: number, b: number) => [number, number];
    readonly has_connection_name_clash: (a: any, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number];
    readonly import_conflicts: (a: number, b: number, c: number, d: number) => [number, number];
    readonly import_sql_ddl: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly import_sql_ddl_into: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly install_panic_hook: () => void;
    readonly layout_metrics: () => [number, number, number];
    readonly migrate_legacy_connection: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number) => [number, number, number];
    readonly migration_sql: (a: any) => [number, number, number];
    readonly parse_and_analyze: (a: number, b: number) => [number, number, number];
    readonly parse_connection_url: (a: number, b: number) => [number, number, number];
    readonly parse_saved_connections: (a: number, b: number) => [number, number, number];
    readonly query_records: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly route_edges: (a: number, b: number, c: any) => [number, number, number];
    readonly search_saved_connections: (a: any, b: number, c: number) => [number, number, number];
    readonly search_schema: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly session_analysis_count: (a: number) => number;
    readonly session_analyze: (a: number, b: number, c: number) => [number, number, number];
    readonly session_auto_layout: (a: number, b: number, c: number, d: any) => [number, number, number];
    readonly session_compute_scene: (a: number, b: number, c: number, d: any) => [number, number, number];
    readonly session_compute_scene_expanded: (a: number, b: number, c: number, d: any) => [number, number, number];
    readonly session_new: () => number;
    readonly session_route_edges: (a: number, b: any) => [number, number, number];
    readonly session_route_grouped_links: (a: number, b: any) => [number, number, number];
    readonly session_route_lineage_edges: (a: number, b: any) => [number, number, number];
    readonly session_set_collapsed_groups: (a: number, b: any) => [number, number];
    readonly session_set_detail: (a: number, b: any) => [number, number];
    readonly session_translate_group: (a: number, b: any, c: number, d: number, e: number, f: number) => [number, number, number];
    readonly snap_drag_rect: (a: any, b: any, c: any) => [number, number, number];
    readonly sorted_saved_connections_view: (a: any) => [number, number, number];
    readonly suggest_connection_name: (a: any) => [number, number, number, number];
    readonly suggest_junction_name: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number];
    readonly swap_dbml_lines: (a: number, b: number, c: number, d: number) => [number, number, number];
    readonly table_colors: () => [number, number];
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __externref_drop_slice: (a: number, b: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
