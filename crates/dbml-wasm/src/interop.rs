//! Interoperabilidade: diagnósticos, diff estrutural, URL de conexão e import/export SQL.

use crate::WasmError;
use crate::line_index::LineIndex;
use crate::types::{
    ConnectionDialect, ConnectionTls, ConnectionUrlError, DiagnosticSeverity, DiffResult,
    ImportResult, ImportWarningDto, MigrationRequest, MigrationResult, MigrationWarningDto,
    ParsedConnectionUrl, WasmDiagnostic,
};
use schema::Schema;
use std::collections::HashSet;

/// Extrai nomes de `Enum` definidos no código DBML (idêntico a `crates/app/src/shell/mod.rs`).
#[must_use]
pub fn extract_enums_from_dbml(text: &str) -> Vec<String> {
    enum_names(&dbml_analysis::analyze(text))
}

/// Nomes de `Enum` do `schema`, sem repetição e na ordem de declaração.
pub(crate) fn enum_names(schema: &Schema) -> Vec<String> {
    let mut seen = HashSet::new();
    schema
        .enums
        .iter()
        .filter(|e| seen.insert(e.name.as_str()))
        .map(|e| e.name.clone())
        .collect()
}

/// Converte um diagnóstico do `dbml_analysis` para a representação do Wasm.
pub(crate) fn convert_diagnostic(
    diag: &dbml_analysis::Diagnostic,
    line_index: &LineIndex,
    text: &str,
) -> WasmDiagnostic {
    let range = line_index.byte_range_to_range(text, diag.range.clone());
    let severity = match diag.severity {
        dbml_analysis::Severity::Error => DiagnosticSeverity::Error,
        dbml_analysis::Severity::Warning => DiagnosticSeverity::Warning,
        dbml_analysis::Severity::Info => DiagnosticSeverity::Info,
    };

    WasmDiagnostic {
        line: range.start.line as usize + 1,
        byte_offset: diag.range.start,
        range,
        severity,
        message: diag.message.clone(),
    }
}

/// Núcleo nativo (testável sem Wasm) de [`diff_dbml`](crate::diff_dbml).
///
/// # Errors
///
/// [`WasmError::InvalidDiffSource`] indicando o lado (`base`/`head`) com erros.
pub fn diff_dbml_impl(base_source: &str, head_source: &str) -> Result<DiffResult, WasmError> {
    let base = analyze_strict("base", base_source)?;
    let head = analyze_strict("head", head_source)?;
    let diff = schema::diff_schemas(&base, &head);
    let summary = diff.summary();
    Ok(DiffResult { diff, summary })
}

/// Núcleo nativo (testável sem Wasm) de [`migration_sql`](crate::migration_sql).
///
/// # Errors
///
/// Falha se um dos lados tiver erros, se o dialeto for desconhecido, se uma dica de renomeação for
/// inválida ou se o modelo não couber no dialeto.
pub fn migration_sql_impl(req: &MigrationRequest) -> Result<MigrationResult, WasmError> {
    use dbml_analysis::migration::{RenameHint, Warning, migrate};
    let base = analyze_strict("base", &req.base)?;
    let head = analyze_strict("head", &req.head)?;
    let dialect = parse_dialect(&req.dialect)?;
    let renames = req
        .renames
        .iter()
        .map(|r| r.parse())
        .collect::<Result<Vec<RenameHint>, _>>()
        .map_err(|e| WasmError::Migration(e.to_string()))?;
    let script = if req.database {
        db_introspect::Drift::between(&head, base, dialect, &req.schemas).migration(&renames)
    } else {
        migrate(&base, &head, dialect, &renames)
    }
    .map_err(|e| WasmError::Migration(e.to_string()))?;
    let dto = |warnings: &[Warning]| {
        warnings
            .iter()
            .map(|w| MigrationWarningDto {
                code: w.code,
                target: w.target.clone(),
                destructive: w.code.is_destructive(),
            })
            .collect()
    };
    Ok(MigrationResult {
        up: script.render_up(),
        down: script.render_down(),
        warnings: dto(&script.warnings),
        down_warnings: dto(&script.down_warnings),
    })
}

/// Núcleo nativo (testável sem Wasm) de [`drift_report`](crate::drift_report).
///
/// # Errors
///
/// Falha se um dos lados tiver erros (`base` é o banco, e `head`, o modelo) ou se o dialeto for
/// desconhecido.
pub fn drift_report_impl(
    model: &str,
    database: &str,
    dialect: &str,
    schemas: &[String],
) -> Result<DiffResult, WasmError> {
    let database = analyze_strict("base", database)?;
    let model = analyze_strict("head", model)?;
    let drift = db_introspect::Drift::between(&model, database, parse_dialect(dialect)?, schemas);
    let diff = drift.diff.inverted();
    let summary = diff.summary();
    Ok(DiffResult { diff, summary })
}

/// Núcleo nativo (testável sem Wasm) de [`bring_to_model`](crate::bring_to_model).
///
/// # Errors
///
/// Falha se o modelo tiver erros: uma tabela escondida pelo erro seria trazida de novo.
pub fn bring_to_model_impl(model: &str, changes: schema::SchemaDiff) -> Result<String, WasmError> {
    let schema = analyze_strict("head", model)?;
    Ok(dbml_edit::apply_diff(model, &schema, &changes.inverted()))
}

fn parse_dialect(dialect: &str) -> Result<dbml_analysis::SqlDialect, WasmError> {
    dialect
        .parse()
        .map_err(|_| WasmError::UnsupportedDialect(dialect.to_owned()))
}

/// Núcleo nativo (testável sem Wasm) de [`parse_connection_url`](crate::parse_connection_url).
///
/// # Errors
///
/// [`ConnectionUrlError`] com o código estável da falha.
pub fn parse_connection_url_impl(url: &str) -> Result<ParsedConnectionUrl, ConnectionUrlError> {
    use db_introspect::{ConnectionParams, Dialect, TlsMode, UrlErrorCode};
    let to_error = |code: UrlErrorCode, message: &str| ConnectionUrlError {
        code: code.key().to_owned(),
        message: message.to_owned(),
    };
    let parsed = ConnectionParams::from_url(url).map_err(|e| to_error(e.code(), e.message()))?;
    let params = parsed.params;
    let dialect = match params.dialect {
        Dialect::Postgres => ConnectionDialect::Postgres,
        Dialect::Mysql => ConnectionDialect::Mysql,
        Dialect::SqlServer => ConnectionDialect::Sqlserver,
        Dialect::Sqlite => ConnectionDialect::Sqlite,
        Dialect::Oracle => {
            return Err(to_error(
                UrlErrorCode::UnsupportedEngine,
                "oracle connections are not supported yet",
            ));
        }
    };
    let tls = match params.tls {
        TlsMode::Auto => ConnectionTls::Auto,
        TlsMode::Verify => ConnectionTls::Verify,
        TlsMode::Require => ConnectionTls::Require,
        TlsMode::Disable => ConnectionTls::Disable,
    };
    Ok(ParsedConnectionUrl {
        dialect,
        host: params.host,
        port: params.port,
        database: params.database,
        user: params.user,
        password: params.password,
        path: params.path,
        trust_server_certificate: params.trust_server_certificate,
        tls,
        schemas: Vec::new(),
        password_masked: parsed.password_masked,
    })
}

/// Analisa `source` falhando no primeiro diagnóstico de severidade erro.
pub(crate) fn analyze_strict(side: &'static str, source: &str) -> Result<Schema, WasmError> {
    let first_error = dbml_analysis::lint(source)
        .into_iter()
        .find(|d| d.severity == dbml_analysis::Severity::Error);
    if let Some(d) = first_error {
        let line = LineIndex::new(source)
            .offset_to_position(source, d.range.start)
            .line;
        return Err(WasmError::InvalidDiffSource {
            side,
            line: line as usize + 1,
            message: d.message,
        });
    }
    Ok(dbml_analysis::analyze(source))
}

pub(crate) fn export_sql_ddl_str(
    source: &str,
    dialect: &str,
) -> Result<String, dbml_analysis::SqlExportError> {
    let parsed = dialect.parse::<dbml_analysis::SqlDialect>()?;
    dbml_analysis::try_export_sql_ddl(source, parsed)
}

pub(crate) fn import_sql_ddl_inner(
    sql: &str,
    dialect: &str,
) -> Result<ImportResult, sql_import::UnknownDialect> {
    import_sql_ddl_known(sql, dialect, &[])
}

/// Import em modo Insert: as tabelas de `existing` (o documento aberto) são alvos válidos de FK.
pub(crate) fn import_sql_ddl_into_inner(
    sql: &str,
    dialect: &str,
    existing: &str,
) -> Result<ImportResult, sql_import::UnknownDialect> {
    let known: Vec<sql_import::KnownTable> = dbml_analysis::analyze(existing)
        .tables
        .iter()
        .map(sql_import::KnownTable::from)
        .collect();
    import_sql_ddl_known(sql, dialect, &known)
}

fn import_sql_ddl_known(
    sql: &str,
    dialect: &str,
    known: &[sql_import::KnownTable],
) -> Result<ImportResult, sql_import::UnknownDialect> {
    let parsed = dialect.parse::<sql_import::SqlDialect>()?;
    let outcome = sql_import::import_sql_ddl_with_known_tables(sql, parsed, known);
    Ok(ImportResult {
        dbml: outcome.dbml,
        warnings: outcome
            .warnings
            .into_iter()
            .map(|w| ImportWarningDto {
                line: w.line,
                column: w.column,
                message: w.message,
            })
            .collect(),
    })
}
