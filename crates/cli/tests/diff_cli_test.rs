//! Integração de `dbml diff`: executa o binário e confere stdout, stderr e código de saída.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dbml_diff_cli_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

fn dbml_diff(args: &[&Path], extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dbml"))
        .arg("diff")
        .args(args)
        .args(extra)
        .output()
        .unwrap()
}

const OLD: &str = "Table users { id int [pk] }\nTable orders { id int [pk]\n user_id int }\n";
const NEW: &str = "Table users { id int [pk]\n email varchar }\nTable orders { id int [pk]\n user_id int }\nRef: orders.user_id > users.id\n";

#[test]
fn exits_1_and_prints_text_when_files_differ() {
    let dir = fixture_dir("differ");
    let (old, new) = (write(&dir, "old.dbml", OLD), write(&dir, "new.dbml", NEW));
    let out = dbml_diff(&[&old, &new], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("+ column email: varchar"), "{stdout}");
    assert!(stdout.contains("+ orders.user_id > users.id"), "{stdout}");
    assert!(
        stdout.contains("Summary: 2 added, 0 removed, 0 modified"),
        "{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn exits_0_when_files_are_equivalent() {
    let dir = fixture_dir("same");
    let (old, new) = (write(&dir, "old.dbml", OLD), write(&dir, "new.dbml", OLD));
    let out = dbml_diff(&[&old, &new], &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "No differences.\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_format_prints_the_schema_diff() {
    let dir = fixture_dir("json");
    let (old, new) = (write(&dir, "old.dbml", OLD), write(&dir, "new.dbml", NEW));
    let out = dbml_diff(&[&old, &new], &["--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["refs"][0]["kind"], "added");
    assert_eq!(v["tables"][0]["kind"], "modified");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn syntax_error_exits_2_naming_the_file() {
    let dir = fixture_dir("syntax");
    let old = write(&dir, "old.dbml", OLD);
    let bad = write(&dir, "broken.dbml", "Table users { id int");
    let out = dbml_diff(&[&old, &bad], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout.len(), 0);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("broken.dbml"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_file_exits_2() {
    let dir = fixture_dir("missing");
    let old = write(&dir, "old.dbml", OLD);
    let out = dbml_diff(&[&old, &dir.join("nope.dbml")], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("nope.dbml"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sql_format_prints_the_up_script_and_warns_on_stderr() {
    let dir = fixture_dir("sql");
    let (old, new) = (write(&dir, "old.dbml", NEW), write(&dir, "new.dbml", OLD));
    let out = dbml_diff(&[&old, &new], &["--format", "sql", "--dialect", "mysql"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("ALTER TABLE `users` DROP COLUMN `email`;"),
        "{stdout}"
    );
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("drops column users.email"), "{stderr}");

    let out = dbml_diff(
        &[&old, &new],
        &["--format", "sql", "--dialect", "mysql", "--down"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("ADD COLUMN `email`")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sql_format_exits_0_with_an_empty_script_and_2_on_a_bad_rename() {
    let dir = fixture_dir("sql_empty");
    let old = write(&dir, "old.dbml", OLD);
    let noted = write(
        &dir,
        "new.dbml",
        &OLD.replace("id int [pk]", "id int [pk, note: 'n']"),
    );
    let sql = ["--format", "sql", "--dialect", "postgres"];
    let out = dbml_diff(&[&old, &noted], &sql);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout.len(), 0);

    let mut args = sql.to_vec();
    args.extend(["--rename", "users.nope=users.id"]);
    let out = dbml_diff(&[&old, &noted], &args);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("users.nope")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Banco SQLite criado pelo próprio script de migração a partir do vazio.
fn sqlite_db(dir: &Path, dbml: &str) -> PathBuf {
    let path = dir.join("app.db");
    let sql = dbml_analysis::export_sql_ddl(dbml, dbml_analysis::SqlDialect::Sqlite);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(&sql)
        .unwrap();
    path
}

#[test]
fn against_reports_drift_without_leaking_the_path_and_migrates() {
    let dir = fixture_dir("against");
    let db = sqlite_db(&dir, OLD);
    let model = write(&dir, "model.dbml", NEW);
    let url = db.display().to_string();

    let out = dbml_diff(&[&model], &["--against", &url]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("- column email: varchar"), "{stdout}");

    let out = dbml_diff(&[&model], &["--against", &url, "--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["source"], "app.db");
    assert_eq!(v["dialect"], "sqlite");
    assert_eq!(v["summary"]["removed"], 2);

    let out = dbml_diff(&[&model], &["--against", &url, "--format", "sql"]);
    assert_eq!(out.status.code(), Some(1));
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(&String::from_utf8(out.stdout).unwrap())
        .unwrap();
    let out = dbml_diff(&[&model], &["--against", &url]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("the database matches the model")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn against_errors_exit_2_and_never_print_the_password() {
    let dir = fixture_dir("against_err");
    let model = write(&dir, "model.dbml", OLD);
    let oracle = dbml_diff(&[&model], &["--against", "oracle://u:s3cr3t@db/app"]);
    assert_eq!(oracle.status.code(), Some(2));
    let stderr = String::from_utf8(oracle.stderr).unwrap();
    assert!(stderr.contains("Oracle"), "{stderr}");
    // Porta 1: a conexão é recusada na hora.
    let refused = dbml_diff(
        &[&model],
        &["--against", "postgres://u:s3cr3t@127.0.0.1:1/app"],
    );
    assert_eq!(refused.status.code(), Some(2));
    let stderr = String::from_utf8(refused.stderr).unwrap() + &stderr;
    assert!(!stderr.contains("s3cr3t"), "{stderr}");
    // NEW e --against juntos não fazem sentido.
    let both = dbml_diff(&[&model, &model], &["--against", "app.db"]);
    assert_eq!(both.status.code(), Some(2));
    let stray = dbml_diff(&[&model, &model], &["--password-stdin"]);
    assert_eq!(stray.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}
