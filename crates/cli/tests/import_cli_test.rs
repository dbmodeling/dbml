//! Integração de `dbml import --into`: FKs para tabelas de um documento base (#263).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BASE_DBML: &str = "Table orders {\n  id int [pk]\n}\n";
const PAGAMENTOS_SQL: &str = "CREATE TABLE pagamentos (id SERIAL PRIMARY KEY, order_id INT NOT NULL REFERENCES orders(id));\n";

fn fixture_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dbml_import_cli_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

fn dbml_import(sql: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dbml"))
        .args(["import", "--dialect", "postgres"])
        .arg(sql)
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn into_keeps_fk_to_table_of_the_base_document() {
    let dir = fixture_dir("into");
    let sql = write(&dir, "b.sql", PAGAMENTOS_SQL);
    let base = write(&dir, "loja.dbml", BASE_DBML);
    let out = dbml_import(&sql, &["--into", base.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stdout.contains("orders.id"), "{stdout}");
    assert!(!stdout.contains("Table orders"), "{stdout}");
    assert!(!stderr.contains("unknown table"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_into_the_fk_is_dropped_with_a_warning() {
    let dir = fixture_dir("plain");
    let sql = write(&dir, "b.sql", PAGAMENTOS_SQL);
    let out = dbml_import(&sql, &[]);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("unknown table `orders`; dropped"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn into_with_a_missing_base_file_fails() {
    let dir = fixture_dir("missing");
    let sql = write(&dir, "b.sql", PAGAMENTOS_SQL);
    let out = dbml_import(
        &sql,
        &["--into", dir.join("nao-existe.dbml").to_str().unwrap()],
    );
    assert!(!out.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}
