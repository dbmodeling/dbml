#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
//! WebAssembly bindings exposing the DB Modeling Rust core (CST parser, semantic
//! analysis, minimal text patcher, clustered auto-layout, and orthogonal routing).

mod commands;
pub mod constants;
mod interop;
pub mod line_index;
mod saved;
mod scene;
pub mod session;
pub mod types;

use db_introspect::saved::{Op, SavedConnections};
use line_index::LineIndex;
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use types::{
    AnalysisResult, Command, ConnectionCandidate, LayoutResult, NodeCoordinate, SavedWasmError,
    WasmDiagnostic,
};
use wasm_bindgen::prelude::*;

pub use layout::{CARD_W, GROUP_PAD, HEADER_H, ROW_H, TABLE_COLORS, card_h};

pub(crate) use commands::apply_command_internal;
pub use commands::compute_minimal_patch;
pub use interop::{
    bring_to_model_impl, diff_dbml_impl, drift_report_impl, extract_enums_from_dbml,
    migration_sql_impl, parse_connection_url_impl,
};
pub(crate) use interop::{
    convert_diagnostic, enum_names, export_sql_ddl_str, import_sql_ddl_inner,
    import_sql_ddl_into_inner,
};
pub use saved::{
    apply_saved_op_impl, find_duplicate_connection_impl, has_connection_name_clash_impl,
    migrate_legacy_connection_impl, parse_saved_connections_impl, search_saved_connections_impl,
    sorted_saved_connections_view_impl, suggest_connection_name_impl,
};
pub use scene::{
    auto_layout_schema, auto_layout_schema_collapsed, build_rounded_svg_path,
    compute_scene_collapsed, compute_scene_internal, group_color, layout_metrics_data,
    route_edges_collapsed, route_edges_for_source, route_edges_internal,
    route_grouped_links_internal, route_lineage_edges_collapsed, table_colors,
    translate_group_positions,
};

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console)]
    fn error(s: &str);
}

/// Instala o hook de pânico para imprimir a mensagem e localização no `console.error`
/// em vez de falhar silenciosamente com `RuntimeError: unreachable` (#76).
#[wasm_bindgen(start)]
pub fn install_panic_hook() {
    #[cfg(target_arch = "wasm32")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            std::panic::set_hook(Box::new(|info| {
                error(&format!("{} {info}", constants::PANIC_LOG_PREFIX));
            }));
        });
    }
}

/// Erro tipado interno do módulo Wasm; convertido em `JsValue` apenas na fronteira JS (#96).
#[derive(Debug, thiserror::Error)]
pub enum WasmError {
    /// Falha ao serializar estrutura Rust para `JsValue`.
    #[error("serialization failed: {0}")]
    Serialize(String),
    /// Falha ao desserializar argumento vindo do JavaScript.
    #[error("deserialization failed: {0}")]
    Deserialize(String),
    /// Dialeto SQL não suportado.
    #[error("unsupported dialect: {0}")]
    UnsupportedDialect(String),
    /// Falha ao exportar o diagrama.
    #[error("export failed: {0}")]
    Export(String),
    /// Falha ao gerar o script de migração.
    #[error("{0}")]
    Migration(String),
    /// Um dos lados do diff tem erros de sintaxe/semântica.
    #[error("{side} has DBML errors: line {line}: {message}")]
    InvalidDiffSource {
        /// Lado com problema (`base` ou `head`).
        side: &'static str,
        /// Linha (1-based) do primeiro erro.
        line: usize,
        /// Mensagem do primeiro erro.
        message: String,
    },
}

impl From<WasmError> for JsValue {
    fn from(err: WasmError) -> Self {
        Self::from_str(&err.to_string())
    }
}

/// Serializa estruturas para `JsValue` garantindo que `HashMap` vire objeto JSON (`{}`) e não `Map`.
fn to_js_json<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    value
        .serialize(&serializer)
        .map_err(|e| WasmError::Serialize(e.to_string()).into())
}

fn saved_err_to_js(err: &SavedWasmError) -> JsValue {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    err.serialize(&serializer)
        .unwrap_or_else(|_| JsValue::from_str(&err.to_string()))
}

fn from_js_saved<T: DeserializeOwned>(val: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(val).map_err(|err| {
        saved_err_to_js(&SavedWasmError::new(
            constants::SAVED_ERR_DESERIALIZE,
            err.to_string(),
        ))
    })
}

fn to_js_saved<T: Serialize>(val: &T) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    val.serialize(&serializer).map_err(|err| {
        saved_err_to_js(&SavedWasmError::new(
            constants::SAVED_ERR_SERIALIZE,
            err.to_string(),
        ))
    })
}

/// Analisa o código-fonte DBML e devolve a projeção semântica (`Schema`), diagnósticos e `Enum`s.
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn parse_and_analyze(source: &str) -> Result<JsValue, JsValue> {
    let mut schema = dbml_analysis::analyze(source);
    schema.strip_records();
    let raw_diagnostics = dbml_analysis::lint(source);
    let line_index = LineIndex::new(source);

    let diagnostics: Vec<WasmDiagnostic> = raw_diagnostics
        .iter()
        .map(|d| convert_diagnostic(d, &line_index, source))
        .collect();
    let enums = extract_enums_from_dbml(source);

    let output = AnalysisResult {
        schema,
        diagnostics,
        enums,
    };

    to_js_json(&output)
}

/// Queries a paginated slice of `Records` rows for `table` on demand (D6).
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn query_records(
    source: &str,
    table: &str,
    offset: usize,
    limit: usize,
) -> Result<JsValue, JsValue> {
    let page = dbml_analysis::query_records(source, table, offset, limit);
    to_js_json(&page)
}

/// Exports SQL DDL for `dialect`, optionally appending `INSERT` seed statements for non-`[example]`
/// `Records` blocks (D8).
///
/// # Errors
///
/// Returns a [`JsValue`] error if `dialect` is unknown or `source` has errors.
#[wasm_bindgen]
pub fn export_sql_with_records(
    source: &str,
    dialect: &str,
    include_records: bool,
) -> Result<String, JsValue> {
    let d: dbml_analysis::SqlDialect = dialect
        .parse()
        .map_err(|_| WasmError::UnsupportedDialect(dialect.to_string()))?;
    dbml_analysis::try_export_sql_ddl_with_records(source, d, include_records)
        .map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Sugere um nome único de tabela associativa para um relacionamento N:N entre duas tabelas.
#[wasm_bindgen]
#[must_use]
pub fn suggest_junction_name(source: &str, left_table: &str, right_table: &str) -> String {
    dbml_edit::suggest_junction_name(source, left_table, right_table)
}

/// Destino da FK de `table.column` sem chutar a primeira tabela (#239).
#[must_use]
pub fn fk_target_dto(source: &str, table: &str, column: &str) -> types::FkTargetDto {
    dbml_edit::fk_target(source, table, column).into()
}

/// Destino da FK de `table.column`: `{ kind: 'inferred' | 'ambiguous' | 'unavailable', ... }`.
///
/// # Errors
///
/// Returns a [`JsValue`] error if serialization fails.
#[wasm_bindgen]
pub fn fk_target(source: &str, table: &str, column: &str) -> Result<JsValue, JsValue> {
    to_js_json(&fk_target_dto(source, table, column))
}

/// Aplica um comando semântico e gera o patch textual mínimo com metadados de UI.
///
/// # Errors
///
/// Returns a [`JsValue`] error if `command_js` cannot be deserialized or serialization fails.
#[wasm_bindgen]
pub fn apply_command(source: &str, command_js: JsValue) -> Result<JsValue, JsValue> {
    let command: Command = serde_wasm_bindgen::from_value(command_js)
        .map_err(|e| JsValue::from_str(&format!("Invalid command: {e}")))?;
    let patch = apply_command_internal(source, command).map_err(|e| JsValue::from_str(&e))?;
    to_js_json(&patch)
}

/// Texto DBML das tabelas `names` para a área de transferência, com as relações entre elas e os
/// enums e `TablePartial`s que usam; `undefined` se nenhuma existe. Cole com `paste_tables`.
#[wasm_bindgen]
#[must_use]
#[expect(
    clippy::needless_pass_by_value,
    reason = "wasm-bindgen only accepts owned Vec<String> arguments"
)]
pub fn copy_tables(source: &str, names: Vec<String>) -> Option<String> {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    dbml_edit::copy_tables(source, &names)
}

/// Alinha ou distribui cartões: recebe `{x, y, w, h}[]` e devolve `{x, y}[]` na mesma ordem.
///
/// `how`: `left`, `center_x`, `right`, `top`, `center_y`, `bottom`, `distribute_x` ou
/// `distribute_y`.
///
/// # Errors
///
/// Returns a [`JsValue`] error if `how` is unknown or `cards_js` is not a list of rectangles.
#[wasm_bindgen]
pub fn arrange_cards(cards_js: JsValue, how: &str) -> Result<JsValue, JsValue> {
    let how = layout::Arrange::from_id(how)
        .ok_or_else(|| JsValue::from_str(&format!("Unknown arrangement '{how}'")))?;
    let cards: Vec<types::CardRect> = serde_wasm_bindgen::from_value(cards_js)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    let rects: Vec<layout::Rect> = cards.into_iter().map(Into::into).collect();
    let out: Vec<NodeCoordinate> = layout::arrange(&rects, how)
        .into_iter()
        .map(|p| NodeCoordinate { x: p.x, y: p.y })
        .collect();
    to_js_json(&out)
}

/// Computes smart-guide and optional grid snapping for a dragged bounding rect (`{x, y, w, h}`)
/// against non-dragged `others` (`{x, y, w, h}[]`).
///
/// # Errors
///
/// Returns a [`JsValue`] error if any argument fails deserialization.
#[wasm_bindgen]
pub fn snap_drag_rect(
    moving_js: JsValue,
    others_js: JsValue,
    options_js: JsValue,
) -> Result<JsValue, JsValue> {
    let moving: types::CardRect = serde_wasm_bindgen::from_value(moving_js)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    let others: Vec<types::CardRect> = serde_wasm_bindgen::from_value(others_js)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    let opts: layout::SnapOptions = if options_js.is_null() || options_js.is_undefined() {
        layout::SnapOptions::default()
    } else {
        serde_wasm_bindgen::from_value::<types::SnapOptionsDto>(options_js)
            .map_err(|e| WasmError::Deserialize(e.to_string()))?
            .into()
    };
    let other_rects: Vec<layout::Rect> = others.into_iter().map(Into::into).collect();
    let res = layout::snap_rect(moving.into(), &other_rects, opts);
    let dto = types::SnapResultDto {
        x: res.x,
        y: res.y,
        guides: res
            .guides
            .into_iter()
            .map(|g| types::SnapGuideDto {
                axis: match g.axis {
                    layout::GuideAxis::Vertical => types::SNAP_AXIS_VERTICAL,
                    layout::GuideAxis::Horizontal => types::SNAP_AXIS_HORIZONTAL,
                },
                coord: g.coord,
                start: g.start,
                end: g.end,
            })
            .collect(),
    };
    to_js_json(&dto)
}

/// Deslocamento (x e y) das cópias dos cartões em `sources` (`{x, y}[]`) que não cai exatamente
/// sobre nenhum cartão de `taken` (`{x, y}[]`): colar de novo forma uma cascata.
///
/// # Errors
///
/// Returns a [`JsValue`] error if an argument is not a list of points.
#[wasm_bindgen]
pub fn copy_offset(sources_js: JsValue, taken_js: JsValue) -> Result<f32, JsValue> {
    let points = |v: JsValue| -> Result<Vec<layout::Pos>, JsValue> {
        let v: Vec<NodeCoordinate> =
            serde_wasm_bindgen::from_value(v).map_err(|e| WasmError::Deserialize(e.to_string()))?;
        Ok(v.into_iter()
            .map(|p| layout::Pos { x: p.x, y: p.y })
            .collect())
    };
    Ok(layout::copy_offset(
        &points(sources_js)?,
        &points(taken_js)?,
    ))
}

/// Lugar livre para um cartão novo (#230/#251): `card` (`{x, y, w, h}`) traz o ponto desejado e o
/// tamanho; o resultado (`{x, y}`) não encosta em nenhum de `obstacles` (`{x, y, w, h}[]`) e fica,
/// se der, inteiro dentro de `visible` (`{x, y, w, h}` ou `null`). Ver [`layout::find_free_spot`].
///
/// # Errors
///
/// Returns a [`JsValue`] error if any argument fails deserialization.
#[wasm_bindgen]
pub fn find_free_spot(
    card_js: JsValue,
    obstacles_js: JsValue,
    visible_js: JsValue,
) -> Result<JsValue, JsValue> {
    let card: types::CardRect = serde_wasm_bindgen::from_value(card_js)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    let obstacles: Vec<types::CardRect> = serde_wasm_bindgen::from_value(obstacles_js)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    let visible: Option<types::CardRect> = if visible_js.is_null() || visible_js.is_undefined() {
        None
    } else {
        Some(
            serde_wasm_bindgen::from_value(visible_js)
                .map_err(|e| WasmError::Deserialize(e.to_string()))?,
        )
    };
    let obstacles: Vec<layout::Rect> = obstacles.into_iter().map(Into::into).collect();
    let card: layout::Rect = card.into();
    let p = layout::find_free_spot(
        layout::Pos {
            x: card.x,
            y: card.y,
        },
        layout::Size {
            w: card.w,
            h: card.h,
        },
        &obstacles,
        visible.map(Into::into),
    );
    to_js_json(&NodeCoordinate { x: p.x, y: p.y })
}

/// Move uma linha para cima ou para baixo (`Alt+Up` / `Alt+Down`) preservando terminadores CRLF/LF.
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn swap_dbml_lines(source: &str, line: usize, up: bool) -> Result<JsValue, JsValue> {
    let has_crlf = source.contains("\r\n");
    let normalized = if has_crlf {
        source.replace("\r\n", "\n")
    } else {
        source.to_string()
    };

    let updated = match dbml_edit::swap_lines(&normalized, line, up) {
        Some((range, replacement)) => {
            let mut full = format!(
                "{}{}{}",
                &normalized[..range.start],
                replacement,
                &normalized[range.end..]
            );
            if has_crlf {
                full = full.replace('\n', "\r\n");
            }
            full
        }
        None => source.to_string(),
    };

    let line_index = LineIndex::new(source);
    let patch = compute_minimal_patch(source, &updated, &line_index);
    to_js_json(&patch)
}

/// Executa a formatação canônica de código do documento DBML.
#[wasm_bindgen]
#[must_use]
pub fn format_dbml(source: &str) -> String {
    dbml_edit::format(source)
}

/// Executa o algoritmo de auto-layout oficial (`auto_layout_schema`: `layout::layered` ou `layout::clustered`).
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn compute_layout(source: &str, _params_js: JsValue) -> Result<JsValue, JsValue> {
    let schema = dbml_analysis::analyze(source);
    let positions = auto_layout_schema(&schema);
    let result = LayoutResult { positions };
    to_js_json(&result)
}

/// Calcula toda a cena geométrica (posições de tabelas, caixas de grupos, FKs, polilinhas ortogonais SVG).
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn compute_scene(source: &str, positions_js: JsValue) -> Result<JsValue, JsValue> {
    let schema = dbml_analysis::analyze(source);
    let provided: Option<HashMap<String, NodeCoordinate>> =
        if positions_js.is_undefined() || positions_js.is_null() {
            None
        } else {
            serde_wasm_bindgen::from_value(positions_js).ok()
        };

    let scene = compute_scene_internal(&schema, provided.as_ref());
    to_js_json(&scene)
}

/// Métricas de geometria: `{card_w, header_h, row_h, group_pad, card_footer_h, row_top_offset,
/// enum_columns, enum_gap_x, enum_base_gap, route_gap, corner_radius}` (px de mundo).
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn layout_metrics() -> Result<JsValue, JsValue> {
    to_js_json(&layout_metrics_data())
}

/// Paleta canônica de cores de tabelas/grupos como `string[]` de hex (`#rrggbb`).
#[wasm_bindgen(js_name = table_colors)]
#[must_use]
pub fn table_colors_js() -> Vec<String> {
    table_colors()
}

/// Arestas roteadas (`RoutedEdge[]`: `points`, `svg_path`, `auto_path`, rótulos) para o `source`
/// e as posições `{nome: {x, y}}`. Tabelas ausentes usam o auto-layout.
///
/// # Errors
///
/// Returns a [`JsValue`] error if `positions_js` is not a `{name: {x, y}}` object or
/// serialization fails.
#[wasm_bindgen]
pub fn route_edges(source: &str, positions_js: JsValue) -> Result<JsValue, JsValue> {
    let positions: HashMap<String, NodeCoordinate> =
        if positions_js.is_undefined() || positions_js.is_null() {
            HashMap::new()
        } else {
            serde_wasm_bindgen::from_value(positions_js)
                .map_err(|e| WasmError::Deserialize(e.to_string()))?
        };
    to_js_json(&route_edges_for_source(source, &positions))
}

/// Exports DBML `source` to SQL DDL for the requested `dialect`
/// (`postgres`, `mysql`, `sqlite`, `sqlserver`/`mssql`, `oracle`).
///
/// # Errors
///
/// Returns an error if `dialect` is not recognized.
#[wasm_bindgen]
pub fn export_sql_ddl(source: &str, dialect: &str) -> Result<String, JsValue> {
    export_sql_ddl_str(source, dialect).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Exports DBML `source` to structured Markdown documentation (table index, Mermaid ER diagram,
/// columns, indexes, relationships, enums, and notes).
#[wasm_bindgen]
#[must_use]
pub fn export_docs_markdown(source: &str, title: &str) -> String {
    let schema = dbml_analysis::analyze(source);
    diagram_export::to_markdown(&schema, title)
}

/// Exports DBML `source` to a self-contained static HTML documentation page.
///
/// When `svg` is empty, an SVG diagram is rendered automatically from the auto-layout scene.
#[wasm_bindgen]
#[must_use]
pub fn export_docs_html(source: &str, title: &str, svg: &str) -> String {
    let schema = dbml_analysis::analyze(source);
    if svg.trim().is_empty() {
        let positions: HashMap<String, (f32, f32)> = auto_layout_schema(&schema)
            .into_iter()
            .map(|(k, p)| (k, (p.x, p.y)))
            .collect();
        let auto_svg = diagram_export::to_svg(
            &schema,
            &positions,
            &diagram_export::EdgeStyles::new(),
            &diagram_export::Theme::dark(),
        );
        diagram_export::to_html(&schema, &auto_svg, title)
    } else {
        diagram_export::to_html(&schema, svg, title)
    }
}

/// Searches tables, columns (names and types), and enums in `source`.
///
/// # Errors
///
/// Returns a [`JsValue`] error if JSON serialization fails.
#[wasm_bindgen]
pub fn search_schema(source: &str, query: &str) -> Result<JsValue, JsValue> {
    let schema = dbml_analysis::analyze(source);
    let hits = dbml_analysis::search_schema(&schema, query);
    to_js_json(&hits)
}

/// Compara dois textos DBML estruturalmente (base vs. head).
///
/// Retorna `{ diff, summary }`: `diff` é o `SchemaDiff` (`tables`, `enums`, `refs`; cada
/// mudança é `{ kind: "added" | "removed" | "modified", value }`) e `summary` é `{ added, removed, modified }` (`SchemaDiff::summary`). Itens casados por nome, sem
/// heurística de rename.
///
/// # Errors
///
/// Retorna erro com prefixo `base` ou `head` se o respectivo texto tiver diagnósticos de
/// severidade erro, ou se a serialização falhar.
#[wasm_bindgen]
pub fn diff_dbml(base_source: &str, head_source: &str) -> Result<JsValue, JsValue> {
    let result = diff_dbml_impl(base_source, head_source)?;
    to_js_json(&result)
}

/// Gera o script SQL (up e down) que leva `base` a `head`, com os avisos à parte.
///
/// Recebe um `MigrationRequest` e devolve um `MigrationResult`.
///
/// # Errors
///
/// Lança uma string se um dos lados tiver erros, se o dialeto ou uma dica de renomeação forem
/// inválidos, ou se a serialização falhar.
#[wasm_bindgen]
pub fn migration_sql(request: JsValue) -> Result<JsValue, JsValue> {
    let request = serde_wasm_bindgen::from_value(request)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    to_js_json(&migration_sql_impl(&request)?)
}

/// Compara o modelo com o catálogo de um banco (`dbml import --url ... --constraint-names`).
///
/// Mesmo formato de [`diff_dbml`], do banco (base) para o modelo (head): `added` só existe no
/// modelo, e `removed`, só no banco. Sem `schemas`, valem os schemas que o modelo usa.
///
/// # Errors
///
/// Retorna erro com prefixo `base` (banco) ou `head` (modelo) se o texto tiver erros.
#[wasm_bindgen]
#[expect(
    clippy::needless_pass_by_value,
    reason = "o wasm-bindgen só recebe listas por valor"
)]
pub fn drift_report(
    model: &str,
    database: &str,
    dialect: &str,
    schemas: Vec<String>,
) -> Result<JsValue, JsValue> {
    to_js_json(&drift_report_impl(model, database, dialect, &schemas)?)
}

/// Leva para o texto do modelo o lado do banco de `changes`, um `SchemaDiff` (ou parte dele)
/// devolvido por [`drift_report`]. Devolve o texto novo, com edições mínimas.
///
/// # Errors
///
/// Retorna erro se `changes` não for um `SchemaDiff` ou se o modelo tiver erros de DBML.
#[wasm_bindgen]
pub fn bring_to_model(model: &str, changes: JsValue) -> Result<String, JsValue> {
    let changes = serde_wasm_bindgen::from_value(changes)
        .map_err(|e| WasmError::Deserialize(e.to_string()))?;
    Ok(bring_to_model_impl(model, changes)?)
}

/// Lê uma string de conexão (`postgres://user:senha@host:porta/banco?sslmode=...`, `sqlite:caminho`
/// ou um caminho puro) e devolve os campos do formulário "Conectar ao banco".
///
/// Sucesso: os campos de `IntrospectRequest` (`dialect`, `host`, `port`, `database`, `user`,
/// `password`, `path`, `trust_server_certificate`, `tls`, `schemas`) mais `password_masked`
/// (verdadeiro quando a senha da URL é o marcador `***`; então `password` vem vazio e o campo
/// Senha deve ser mantido). Falha: lança `{ code, message }` com `code` estável
/// (`empty`, `unknown_scheme`, `unsupported_engine`, `malformed`, `missing_host`,
/// `invalid_port`).
///
/// # Errors
///
/// Lança o objeto `{ code, message }` descrito acima, ou um erro de serialização.
#[wasm_bindgen]
pub fn parse_connection_url(url: &str) -> Result<JsValue, JsValue> {
    match parse_connection_url_impl(url) {
        Ok(parsed) => to_js_json(&parsed),
        Err(error) => Err(to_js_json(&error).unwrap_or_else(|serialize_error| serialize_error)),
    }
}

/// Identifies DBML objects that conflict with an import in append mode.
#[must_use]
#[wasm_bindgen]
pub fn import_conflicts(existing: &str, incoming: &str) -> Vec<String> {
    dbml_analysis::import_conflicts(existing, incoming)
}

/// Imports SQL DDL written for `dialect` (`postgres`, `mysql`, `sqlite`) into DBML.
///
/// Returns `{ dbml, warnings: [{ line, column, message }] }`. Unsupported or malformed
/// statements never fail the call; they are reported in `warnings`.
///
/// # Errors
///
/// Returns an error if `dialect` is not recognized or serialization fails.
#[wasm_bindgen]
pub fn import_sql_ddl(sql: &str, dialect: &str) -> Result<JsValue, JsValue> {
    let result =
        import_sql_ddl_inner(sql, dialect).map_err(|e| JsValue::from_str(&e.to_string()))?;
    to_js_json(&result)
}

/// Like [`import_sql_ddl`], for the Insert mode: foreign keys may also reference the tables of
/// `existing` (the DBML of the open document), which are never emitted.
///
/// # Errors
///
/// Returns an error if `dialect` is not recognized or serialization fails.
#[wasm_bindgen]
pub fn import_sql_ddl_into(sql: &str, dialect: &str, existing: &str) -> Result<JsValue, JsValue> {
    let result = import_sql_ddl_into_inner(sql, dialect, existing)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    to_js_json(&result)
}

/// Parses a `connections.json` payload into a [`SavedConnections`] object.
///
/// # Errors
///
/// Throws `{ code, message }` (`malformed_json`, `future_version`, or `serialize_error`).
#[wasm_bindgen]
pub fn parse_saved_connections(json: &str) -> Result<JsValue, JsValue> {
    let parsed = parse_saved_connections_impl(json).map_err(|e| saved_err_to_js(&e))?;
    to_js_saved(&parsed)
}

/// Applies an [`Op`] to `state_json` and returns `{ state, applied }`.
///
/// # Errors
///
/// Throws `{ code, message }` if `state_json` or `op_val` is invalid, if `state_json` has a
/// future version, or if `op_val` attempts to save an unsupported dialect.
#[wasm_bindgen]
pub fn apply_saved_op(state_json: &str, op_val: JsValue) -> Result<JsValue, JsValue> {
    let op: Op = from_js_saved(op_val)?;
    let result = apply_saved_op_impl(state_json, &op).map_err(|e| saved_err_to_js(&e))?;
    to_js_saved(&result)
}

/// Suggests a default display name (`user@host/db` or SQLite file name) for a connection candidate.
///
/// # Errors
///
/// Throws `{ code, message }` (`deserialize_error`) if `conn_val` is not a valid candidate object.
#[wasm_bindgen]
pub fn suggest_connection_name(conn_val: JsValue) -> Result<String, JsValue> {
    let candidate: ConnectionCandidate = from_js_saved(conn_val)?;
    Ok(suggest_connection_name_impl(&candidate))
}

/// Searches saved connections by name, host, database, SQLite path, or group name (case-insensitive).
///
/// # Errors
///
/// Throws `{ code, message }` if `state_val` cannot be deserialized or serialization fails.
#[wasm_bindgen]
pub fn search_saved_connections(state_val: JsValue, query: &str) -> Result<JsValue, JsValue> {
    let state: SavedConnections = from_js_saved(state_val)?;
    to_js_saved(&search_saved_connections_impl(&state, query))
}

/// Returns groups and ungrouped connections sorted in natural alphabetical order (ungrouped last).
///
/// # Errors
///
/// Throws `{ code, message }` if `state_val` cannot be deserialized or serialization fails.
#[wasm_bindgen]
pub fn sorted_saved_connections_view(state_val: JsValue) -> Result<JsValue, JsValue> {
    let state: SavedConnections = from_js_saved(state_val)?;
    to_js_saved(&sorted_saved_connections_view_impl(&state))
}

/// Finds an existing saved connection matching `candidate_val`, or `null` if none matches.
///
/// # Errors
///
/// Throws `{ code, message }` if `state_val` or `candidate_val` cannot be deserialized, or if
/// serialization fails.
#[wasm_bindgen]
pub fn find_duplicate_connection(
    state_val: JsValue,
    candidate_val: JsValue,
) -> Result<JsValue, JsValue> {
    let state: SavedConnections = from_js_saved(state_val)?;
    let candidate: ConnectionCandidate = from_js_saved(candidate_val)?;
    to_js_saved(&find_duplicate_connection_impl(&state, &candidate))
}

/// Returns `true` when another connection in `group_id` already uses `name` (case-insensitive, trimmed).
///
/// # Errors
///
/// Throws `{ code, message }` (`deserialize_error`) if `state_val` cannot be deserialized.
#[wasm_bindgen]
#[expect(
    clippy::needless_pass_by_value,
    reason = "wasm-bindgen requires owned Option<String> arguments"
)]
pub fn has_connection_name_clash(
    state_val: JsValue,
    name: &str,
    group_id: Option<String>,
    exclude_id: Option<String>,
) -> Result<bool, JsValue> {
    let state: SavedConnections = from_js_saved(state_val)?;
    Ok(has_connection_name_clash_impl(
        &state,
        name,
        group_id.as_deref(),
        exclude_id.as_deref(),
    ))
}

/// Migrates a legacy VS Code connection string into `{ connection, password }` without storing any
/// password inside `connection`.
///
/// # Errors
///
/// Throws `{ code, message }` (`unsupported_dialect`, `invalid_id`, `dialect_mismatch`, or a URL
/// error code). Error messages never contain any password.
#[wasm_bindgen]
#[expect(
    clippy::needless_pass_by_value,
    reason = "wasm-bindgen requires owned Option<String> arguments"
)]
pub fn migrate_legacy_connection(
    dialect: &str,
    connection_string: &str,
    id: &str,
    name: Option<String>,
) -> Result<JsValue, JsValue> {
    let result = migrate_legacy_connection_impl(dialect, connection_string, id, name.as_deref())
        .map_err(|e| saved_err_to_js(&e))?;
    to_js_saved(&result)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod collapse_tests;
