use sql_import::{SqlDialect, import_sql_ddl};

#[test]
fn imports_insert_statements_as_single_records_block_per_table() {
    let sql = r"
CREATE TABLE users (
  id INT PRIMARY KEY,
  name VARCHAR(100),
  active BOOLEAN
);

INSERT INTO users (id, name, active) VALUES (1, 'Alice', TRUE);
INSERT INTO users (id, name, active) VALUES (2, 'O''Brien', FALSE), (3, NULL, TRUE);
";
    let res = import_sql_ddl(sql, SqlDialect::Postgres);
    assert!(
        res.warnings.is_empty(),
        "unexpected warnings: {:?}",
        res.warnings
    );
    assert!(
        res.dbml.contains("Records users(id, name, active) {"),
        "{}",
        res.dbml
    );
    assert!(res.dbml.contains("  1, 'Alice', true\n"), "{}", res.dbml);
    assert!(
        res.dbml.contains("  2, 'O\\'Brien', false\n"),
        "{}",
        res.dbml
    );
    assert!(res.dbml.contains("  3, null, true\n"), "{}", res.dbml);

    // Round-trip through dbml-analysis
    let schema = dbml_analysis::analyze(&res.dbml);
    let users = schema.table("users").expect("users");
    assert_eq!(users.record_count, 3);
    assert_eq!(users.records.as_ref().unwrap().rows[1][1].raw, "O'Brien");
}
