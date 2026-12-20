//! Subcomandos que não sobem o servidor: `export`, `docs`, `diff` e `import`.

use anyhow::Context as _;
use dbml_cli::args::{CliDialect, CliTlsMode, Commands, DocsFormat, ExportFormat, ImportDialect};
use dbml_cli::diff;
use std::path::Path;

/// `true` para os subcomandos que terminam sem subir o servidor (`run`/`serve` o sobem).
pub(crate) const fn is_standalone(command: &Commands) -> bool {
    !matches!(command, Commands::Run { .. } | Commands::Serve { .. })
}

/// Executa um subcomando que não sobe o servidor (ver [`is_standalone`]).
pub(crate) async fn run(command: Commands) -> anyhow::Result<()> {
    match command {
        Commands::Run { .. } | Commands::Serve { .. } => {
            anyhow::bail!("run/serve commands start the web server and are not standalone")
        }
        Commands::Relay {
            host,
            port,
            secret,
            max_rooms,
            trust_proxy,
        } => {
            dbml_cli::room::http::run_relay_server(&host, port, secret, max_rooms, trust_proxy)
                .await
        }
        Commands::RtcEdge => {
            // O stdin do processo pode ter uma leitura bloqueante pendente quando o encerramento
            // parte do edge (ex.: convite recusado): sair direto evita esperar por ela.
            let outcome = dbml_cli::rtc_edge::run_stdio().await;
            let code = i32::from(outcome.is_err());
            std::process::exit(code);
        }
        Commands::AcpBridge { root } => {
            // Como o rtc-edge: o stdin pode ter uma leitura bloqueante pendente; sair direto.
            let outcome = dbml_cli::acp_bridge::run_stdio(root).await;
            std::process::exit(i32::from(outcome.is_err()));
        }
        Commands::Export {
            file,
            format,
            dialect,
            with_records,
            output,
            force,
        } => run_export(
            &file,
            format,
            dialect,
            with_records,
            output.as_deref(),
            force,
        ),
        Commands::Docs {
            file,
            format,
            output,
            title,
            force,
        } => run_docs(&file, format, output.as_deref(), title.as_deref(), force),
        Commands::Diff {
            old,
            new,
            format,
            dialect,
            renames,
            down,
            against,
            schemas,
            password_stdin,
            tls,
        } => {
            let options = diff::DiffOptions {
                format,
                dialect: dialect.map(CliDialect::to_sql_dialect),
                renames,
                down,
            };
            let outcome = match (against, new) {
                (Some(url), _) => match resolve_url(&url, password_stdin, tls) {
                    Ok(url) => Box::pin(diff::run_drift(&old, &url, &schemas, &options)).await,
                    Err(err) => Err(err),
                },
                // O clap não aplica `requires = "against"` quando NEW, que conflita com ele, está presente.
                (None, _) if password_stdin || !schemas.is_empty() || tls != CliTlsMode::Auto => {
                    Err(anyhow::anyhow!(
                        "--schema, --password-stdin and --tls need --against"
                    ))
                }
                (None, Some(new)) => diff::run_diff(&old, &new, &options),
                (None, None) => Err(anyhow::anyhow!("`dbml diff` needs NEW or --against")),
            };
            finish_diff(outcome)
        }
        Commands::Import {
            file,
            dialect,
            url,
            schemas,
            password_stdin,
            tls,
            constraint_names,
            test,
            into,
            output,
            force,
        } => {
            if let Some(url) = url {
                let url = resolve_url(&url, password_stdin, tls)?;
                if test {
                    return run_test_url(&url).await;
                }
                let options = db_introspect::Options {
                    schemas,
                    constraint_names,
                    ..db_introspect::Options::default()
                };
                return run_import_url(&url, &options, output.as_deref(), force).await;
            }
            let (Some(file), Some(dialect)) = (file, dialect) else {
                anyhow::bail!("`dbml import` needs FILE and --dialect, or --url");
            };
            run_import(&file, dialect, into.as_deref(), output.as_deref(), force)
        }
    }
}

fn run_export(
    file: &Path,
    format: ExportFormat,
    dialect: CliDialect,
    with_records: bool,
    output: Option<&Path>,
    force: bool,
) -> anyhow::Result<()> {
    let src = std::fs::read_to_string(file)?;
    let out = match format {
        ExportFormat::Sql => dbml_analysis::try_export_sql_ddl_with_records(
            &src,
            dialect.to_sql_dialect(),
            with_records,
        )?,
    };
    write_output(&out, output, force)
}

/// Completa a URL de um banco com a senha de `--password-stdin` ou `DBML_PASSWORD` e o modo TLS.
fn resolve_url(url: &str, password_stdin: bool, tls: CliTlsMode) -> anyhow::Result<String> {
    let password = if password_stdin {
        Some(("--password-stdin", read_password_stdin()?))
    } else {
        std::env::var("DBML_PASSWORD")
            .ok()
            .filter(|p| !p.is_empty())
            .map(|p| ("DBML_PASSWORD", p))
    };
    let (url, warning) = apply_password(url, password);
    if let Some(warning) = warning {
        eprintln!("warning: {warning}");
    }
    Ok(db_introspect::with_tls_mode(&url, tls.to_tls_mode()).into_owned())
}

/// Prints the outcome of `dbml diff` and exits the process: 0 same, 1 different, 2 error.
fn finish_diff(outcome: anyhow::Result<diff::DiffReport>) -> anyhow::Result<()> {
    use std::io::Write as _;
    let code = match outcome {
        Ok(report) => {
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            let mut stdout = std::io::stdout().lock();
            let _ = stdout.write_all(report.output.as_bytes());
            let _ = stdout.flush();
            report.exit_code()
        }
        Err(err) => {
            eprintln!("error: {err:#}");
            diff::EXIT_ERROR
        }
    };
    std::process::exit(code);
}

/// Connects, runs a trivial query and prints the server version and schemas as JSON.
async fn run_test_url(url: &str) -> anyhow::Result<()> {
    let out = db_introspect::test_connection(url, &db_introspect::Options::default())
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "{}",
        serde_json::json!({ "server": out.server, "schemas": out.schemas })
    );
    Ok(())
}

/// Reads the catalog of a live database (read-only) and writes it as DBML.
async fn run_import_url(
    url: &str,
    options: &db_introspect::Options,
    output: Option<&Path>,
    force: bool,
) -> anyhow::Result<()> {
    let outcome = db_introspect::introspect_with(url, options)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    for w in &outcome.warnings {
        eprintln!("{}: warning: {w}", db_introspect::mask_url(url));
    }
    write_output(&outcome.dbml, output, force)
}

/// Whether the URL already carries `user:password@`.
fn url_has_password(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split_once('/').map_or(rest, |(a, _)| a);
    authority
        .rsplit_once('@')
        .is_some_and(|(userinfo, _)| userinfo.contains(':'))
}

/// Injects the password given via `--password-stdin`/`DBML_PASSWORD` into `url`. When the URL
/// already has one, the URL wins (as before) and a warning says so, so the ignored value is not a
/// silent surprise.
fn apply_password(url: &str, password: Option<(&str, String)>) -> (String, Option<String>) {
    let Some((source, password)) = password else {
        return (url.to_owned(), None);
    };
    if url_has_password(url) {
        let warning = format!(
            "the URL already contains a password; the one from {source} is ignored and the URL's password is used"
        );
        return (url.to_owned(), Some(warning));
    }
    (db_introspect::with_password(url, &password), None)
}

fn read_password_stdin() -> anyhow::Result<String> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("failed to read the password from stdin")?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

fn write_output(content: &str, output: Option<&Path>, force: bool) -> anyhow::Result<()> {
    if let Some(out_path) = output {
        if let Err(err) = write_atomic(out_path, content.as_bytes(), force) {
            if err.kind() == std::io::ErrorKind::AlreadyExists {
                anyhow::bail!(
                    "output file `{}` already exists (pass --force to overwrite)",
                    out_path.display()
                );
            }
            return Err(err)
                .with_context(|| format!("failed to write output file `{}`", out_path.display()));
        }
    } else {
        print!("{content}");
    }
    Ok(())
}

fn run_import(
    file: &Path,
    dialect: ImportDialect,
    into: Option<&Path>,
    output: Option<&Path>,
    force: bool,
) -> anyhow::Result<()> {
    let src = std::fs::read_to_string(file)
        .with_context(|| format!("failed to read SQL file `{}`", file.display()))?;
    let known = match into {
        Some(base) => {
            let dbml = std::fs::read_to_string(base)
                .with_context(|| format!("failed to read base DBML file `{}`", base.display()))?;
            let schema = dbml_analysis::analyze(&dbml);
            schema
                .tables
                .iter()
                .map(sql_import::KnownTable::from)
                .collect()
        }
        None => Vec::new(),
    };
    let outcome =
        sql_import::import_sql_ddl_with_known_tables(&src, dialect.to_sql_dialect(), &known);
    for w in &outcome.warnings {
        eprintln!(
            "{}:{}:{}: warning: {}",
            file.display(),
            w.line,
            w.column,
            w.message
        );
    }
    write_output(&outcome.dbml, output, force)
}

fn write_atomic(path: &Path, bytes: &[u8], force: bool) -> std::io::Result<()> {
    use std::io::Write as _;
    if force {
        return atomic_write::atomic_write(path, bytes);
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output.dbml");
    let mut n = 0;
    let (tmp, mut file) = loop {
        let tmp = parent.join(format!(".{file_name}.{}.{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => break (tmp, file),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(err) => return Err(err),
        }
    };
    let written = file.write_all(bytes);
    drop(file);
    let result = written.and_then(|()| std::fs::hard_link(&tmp, path));
    let _ = std::fs::remove_file(&tmp);
    result
}

/// Generates static HTML or Markdown documentation from a `.dbml` file.
fn run_docs(
    file: &Path,
    format: DocsFormat,
    output: Option<&Path>,
    title: Option<&str>,
    force: bool,
) -> anyhow::Result<()> {
    let src = std::fs::read_to_string(file)
        .with_context(|| format!("failed to read {}", file.display()))?;
    let schema = dbml_analysis::analyze(&src);
    let doc_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| file.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .unwrap_or_else(|| "Database Documentation".to_owned());

    let content = match format {
        DocsFormat::Md => diagram_export::to_markdown(&schema, &doc_title),
        DocsFormat::Html => {
            let positions = compute_docs_positions(&schema, file);
            let svg = diagram_export::to_svg(
                &schema,
                &positions,
                &diagram_export::EdgeStyles::new(),
                &diagram_export::Theme::dark(),
            );
            diagram_export::to_html(&schema, &svg, &doc_title)
        }
    };

    let resolved_output = output.map(|out| resolve_docs_output_path(out, format));
    if let Some(ref target) = resolved_output
        && let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }
    write_output(&content, resolved_output.as_deref(), force)
}

fn resolve_docs_output_path(out: &Path, format: DocsFormat) -> std::path::PathBuf {
    let raw = out.to_string_lossy();
    let is_dir_target =
        out.is_dir() || raw.ends_with('/') || raw.ends_with('\\') || out.extension().is_none();
    if is_dir_target {
        let filename = match format {
            DocsFormat::Html => "index.html",
            DocsFormat::Md => "README.md",
        };
        out.join(filename)
    } else {
        out.to_path_buf()
    }
}

fn compute_docs_positions(
    schema: &schema::Schema,
    dbml_path: &Path,
) -> std::collections::HashMap<String, (f32, f32)> {
    let col_counts: Vec<usize> = schema.tables.iter().map(|t| t.columns.len()).collect();
    let idx = |n: &str| {
        schema
            .tables
            .iter()
            .position(|t| t.qualified_name() == n)
            .or_else(|| {
                (!n.contains('.'))
                    .then(|| schema.tables.iter().position(|t| t.name == n))
                    .flatten()
            })
    };
    let edges: Vec<_> = schema
        .refs
        .iter()
        .filter_map(|r| {
            Some((
                idx(&r.from.qualified_table())?,
                idx(&r.to.qualified_table())?,
            ))
        })
        .collect();
    let clusters = (!schema.groups.is_empty()).then(|| {
        let mut c: Vec<Vec<usize>> = schema
            .groups
            .iter()
            .map(|g| g.tables.iter().filter_map(|t| idx(t)).collect())
            .collect();
        c.push(
            (0..schema.tables.len())
                .filter(|&i| {
                    schema
                        .group_of(&schema.tables[i].qualified_name())
                        .is_none()
                })
                .collect(),
        );
        c
    });
    let mut positions: std::collections::HashMap<String, (f32, f32)> =
        layout::compute_diagram_positions(&col_counts, &edges, clusters.as_deref())
            .into_iter()
            .zip(&schema.tables)
            .map(|(p, t)| (t.qualified_name(), (p.x, p.y)))
            .collect();

    // Overlay saved sidecar coordinates when present.
    let sidecar_path = std::path::PathBuf::from(format!("{}.layout.json", dbml_path.display()));
    if let Ok(raw) = std::fs::read_to_string(&sidecar_path)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let Some(tables) = val.get("tables").and_then(|v| v.as_object())
    {
        for (name, coord) in tables {
            if let (Some(x), Some(y)) = (
                coord.get("x").and_then(serde_json::Value::as_f64),
                coord.get("y").and_then(serde_json::Value::as_f64),
            ) {
                #[allow(clippy::cast_possible_truncation)]
                positions.insert(name.clone(), (x as f32, y as f32));
            }
        }
    }
    positions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn run_import_url_reads_sqlite_file_read_only() {
        let dir = std::env::temp_dir();
        let db = dir.join(format!("dbml_cli_url_{}.sqlite", std::process::id()));
        let out = dir.join(format!("dbml_cli_url_{}.dbml", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(&out);
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();
        drop(conn);
        run_import_url(
            db.to_str().unwrap(),
            &db_introspect::Options::default(),
            Some(&out),
            false,
        )
        .await
        .unwrap();
        let dbml = std::fs::read_to_string(&out).unwrap();
        assert!(
            dbml.contains("Table t {") && dbml.contains("name text [not null]"),
            "{dbml}"
        );
        assert!(
            run_import_url(
                db.to_str().unwrap(),
                &db_introspect::Options::default(),
                Some(&out),
                false
            )
            .await
            .is_err()
        );
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn warns_when_the_url_already_has_a_password() {
        assert!(url_has_password("postgres://u:p@h/db"));
        assert!(!url_has_password("postgres://u@h/db"));
        assert!(!url_has_password("postgres://h:5432/db"));
        assert!(!url_has_password("app.sqlite"));

        let (url, warning) =
            apply_password("postgres://u:p@h/db", Some(("DBML_PASSWORD", "x".into())));
        assert_eq!(url, "postgres://u:p@h/db");
        let warning = warning.unwrap();
        assert!(warning.contains("DBML_PASSWORD") && warning.contains("URL's password is used"));
        assert!(!warning.contains(":p@"), "o aviso não pode ecoar a senha");

        let (url, warning) =
            apply_password("postgres://u@h/db", Some(("--password-stdin", "s3".into())));
        assert_eq!(url, "postgres://u:s3@h/db");
        assert!(warning.is_none());
        let (url, warning) = apply_password("postgres://u:p@h/db", None);
        assert_eq!((url.as_str(), warning), ("postgres://u:p@h/db", None));
    }

    #[test]
    fn run_import_writes_output_and_refuses_overwrite_without_force() {
        let dir = std::env::temp_dir().join(format!("dbml_cli_import_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sql_path = dir.join("schema.sql");
        let out_path = dir.join("schema.dbml");
        std::fs::write(&sql_path, "CREATE TABLE users (id serial PRIMARY KEY);").unwrap();

        run_import(
            &sql_path,
            ImportDialect::Postgres,
            None,
            Some(&out_path),
            false,
        )
        .unwrap();
        let dbml = std::fs::read_to_string(&out_path).unwrap();
        assert!(dbml.contains("Table users {"));

        let err = run_import(
            &sql_path,
            ImportDialect::Postgres,
            None,
            Some(&out_path),
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("--force"));

        run_import(
            &sql_path,
            ImportDialect::Postgres,
            None,
            Some(&out_path),
            true,
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_output_preserves_existing_file_and_writes_new_file() {
        let dir = std::env::temp_dir().join(format!("dbml_cli_export_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("schema.sql");
        let _ = std::fs::remove_file(&out);
        write_output("first", Some(&out), false).unwrap();
        let err = write_output("second", Some(&out), false).unwrap_err();
        assert!(err.to_string().contains("pass --force to overwrite"));
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "first");
        write_output("second", Some(&out), true).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_docs_generates_html_and_markdown_in_directory() {
        let dir = std::env::temp_dir().join(format!("dbml_cli_docs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dbml_path = dir.join("shop.dbml");
        std::fs::write(
            &dbml_path,
            "Table users {\n  id int [pk]\n  Note: 'User accounts'\n}\n",
        )
        .unwrap();

        let out_dir = dir.join("docs");
        run_docs(&dbml_path, DocsFormat::Html, Some(&out_dir), None, false).unwrap();
        let html = std::fs::read_to_string(out_dir.join("index.html")).unwrap();
        assert!(html.contains("<title>shop</title>"));
        assert!(html.contains("User accounts"));
        assert!(html.contains("<svg"));

        run_docs(&dbml_path, DocsFormat::Md, Some(&out_dir), None, false).unwrap();
        let md = std::fs::read_to_string(out_dir.join("README.md")).unwrap();
        assert!(md.contains("# shop"));
        assert!(md.contains("```mermaid"));
        assert!(md.contains("User accounts"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
