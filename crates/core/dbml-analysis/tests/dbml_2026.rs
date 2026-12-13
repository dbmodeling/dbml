use dbml_analysis::{
    Severity, SqlDialect, analyze, export_sql_ddl, export_sql_ddl_with_records, lint, query_records,
};
use schema::{CustomPropertyKind, RecordValueKind};

#[test]
fn table_partial_resolution_position_overrides_and_sql_export() {
    let src = r"
TablePartial base [headerColor: #ff0000, note: 'base note'] {
  id int [pk, not null]
  created_at timestamp [default: `now()`]
  shared varchar
}

TablePartial extra [headerColor: #00ff00] {
  shared text [unique]
  updated_at timestamp
  indexes {
    shared [unique]
  }
}

Table users {
  ~base
  name varchar
  ~extra
  id bigint [pk]
}
";
    let schema = analyze(src);
    let users = schema.table("users").expect("users table");
    let col_names: Vec<&str> = users.columns.iter().map(|c| c.name.as_str()).collect();
    // `id` is local (wins over base.id, stays at local position);
    // `shared` from extra wins over base.shared (stays at ~extra position).
    assert_eq!(
        col_names,
        vec!["created_at", "name", "shared", "updated_at", "id"]
    );
    assert_eq!(users.columns[0].origin.as_deref(), Some("base"));
    assert_eq!(users.columns[1].origin, None);
    assert_eq!(users.columns[2].origin.as_deref(), Some("extra"));
    assert_eq!(users.columns[2].ty, "text");
    assert_eq!(users.columns[4].origin, None);
    assert_eq!(users.columns[4].ty, "bigint");
    // Last partial wins for headerColor, base provides note
    assert_eq!(users.color.as_deref(), Some("#00ff00"));
    assert_eq!(users.note.as_deref(), Some("base note"));
    assert_eq!(users.indexes.len(), 1);

    // No lint errors on conflict
    let errors: Vec<_> = lint(src)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");

    // SQL export contains inherited columns
    let sql = export_sql_ddl(src, SqlDialect::Postgres);
    assert!(sql.contains("\"created_at\""), "{sql}");
    assert!(sql.contains("\"updated_at\""), "{sql}");
}

#[test]
fn table_partial_lint_missing_and_duplicate() {
    let src = r"
TablePartial ts {
  created_at timestamp
}
Table users {
  id int [pk]
  ~ts
  ~ts
  ~missing_partial
}
";
    let diags = lint(src);
    assert!(
        diags
            .iter()
            .any(|d| d.severity == Severity::Error && d.message.contains("missing_partial"))
    );
    assert!(
        diags.iter().any(
            |d| d.severity == Severity::Warning && d.message.contains("Duplicate TablePartial")
        )
    );
}

#[test]
fn records_parsing_pagination_lint_and_sql_seed_export() {
    let src = r"
enum Status {
  active
  inactive
}

Table users {
  id int [pk]
  name varchar
  age int
  status Status
}

Table posts {
  id int [pk]
  user_id int [ref: > users.id]
  title varchar
  records [example] {
    1, 1, 'Example only'
  }
}

records users(id, name, age, status) {
  1, 'Alice', 30, Status.active
  2, 'O\'Brien', null, 'inactive'
  3, 'Charlie', , Status.active
}
";
    let schema = analyze(src);
    let users = schema.table("users").expect("users");
    assert_eq!(users.record_count, 3);
    let recs = users.records.as_ref().expect("users records");
    assert!(!recs.example);
    assert_eq!(recs.rows[1][1].raw, "O'Brien");
    assert_eq!(recs.rows[1][1].kind, RecordValueKind::String);
    assert_eq!(recs.rows[1][2].kind, RecordValueKind::Null);
    assert_eq!(recs.rows[2][2].kind, RecordValueKind::Empty);
    assert_eq!(recs.rows[0][3].kind, RecordValueKind::Enum);

    // Pagination query (D6)
    let page = query_records(src, "users", 1, 2).expect("page");
    assert_eq!(page.total_rows, 3);
    assert_eq!(page.offset, 1);
    assert_eq!(page.rows.len(), 2);
    assert_eq!(page.rows[0][1].raw, "O'Brien");

    // strip_records preserves count while dropping rows (D6)
    let mut stripped = schema.clone();
    stripped.strip_records();
    assert_eq!(stripped.table("users").unwrap().record_count, 3);
    assert!(stripped.table("users").unwrap().records.is_none());

    // SQL export with records includes users INSERT and skips posts [example]
    let sql = export_sql_ddl_with_records(src, SqlDialect::Mysql, true);
    assert!(sql.contains("INSERT INTO `users`"), "{sql}");
    assert!(sql.contains("'O''Brien'"), "{sql}");
    assert!(!sql.contains("INSERT INTO `posts`"), "{sql}");

    let errors: Vec<_> = lint(src)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
}

#[test]
fn records_lint_catches_duplicates_unknown_col_arity_and_type_mismatch() {
    let src = r"
Table users {
  id int [pk]
  active boolean
  records {
    1, true
  }
}
records users(id, ghost_col) {
  'not_a_number', 1, 'extra'
}
";
    let diags = lint(src);
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("Duplicate Records"))
    );
    assert!(diags.iter().any(|d| d.message.contains("ghost_col")));
    assert!(diags.iter().any(|d| d.message.contains("expected 2")));
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("incompatible with numeric"))
    );
}

#[test]
fn custom_properties_and_metadata_precedence_and_lint() {
    let src = r"
Table users [owner: 'jane', sla_hours: 24, pii: true, brand: #3498DB] {
  id int [pk, masking: 'partial']
  email varchar [classification: 'confidential']
}

TableGroup core [team: 'growth'] {
  users
}

Metadata Table users {
  owner: 'david'
  note: 'owned by david'
}

Metadata Column users.id {
  masking: 'full'
}
";
    let schema = analyze(src);
    let users = schema.table("users").expect("users");
    assert_eq!(users.properties["owner"].value, "david");
    assert_eq!(users.properties["owner"].kind, CustomPropertyKind::String);
    assert_eq!(users.properties["sla_hours"].value, "24");
    assert_eq!(
        users.properties["sla_hours"].kind,
        CustomPropertyKind::Number
    );
    assert_eq!(users.properties["pii"].value, "true");
    assert_eq!(users.properties["pii"].kind, CustomPropertyKind::Bool);
    assert_eq!(users.properties["brand"].value, "#3498DB");
    assert_eq!(users.properties["brand"].kind, CustomPropertyKind::Color);
    assert_eq!(users.note.as_deref(), Some("owned by david"));
    assert_eq!(users.columns[0].properties["masking"].value, "full");
    assert_eq!(schema.groups[0].properties["team"].value, "growth");

    let errors: Vec<_> = lint(src)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");

    // Bad metadata target and bare value
    let bad = r"
Table t [owner: bare_ident] {
  id int [pk]
}
Metadata Table missing {
  owner: 'x'
}
";
    let bad_diags = lint(bad);
    assert!(
        bad_diags
            .iter()
            .any(|d| d.message.contains("Invalid value for custom property"))
    );
    assert!(
        bad_diags
            .iter()
            .any(|d| d.message.contains("does not exist"))
    );
}

#[test]
fn dep_lineage_all_forms_validation_and_excluded_from_sql() {
    let src = r"
Table raw_orders {
  id int [pk]
  amount decimal
}
Table stg_orders [dep: <- raw_orders] {
  id int [pk]
  revenue decimal [dep: -> report.total]
}
Table report {
  total decimal
}
Dep order_pipe [color: #79AD51] {
  raw_orders.amount -> stg_orders.revenue
  note: 'Transform amount'
  owner: 'data-team'
}
";
    let schema = analyze(src);
    assert_eq!(schema.deps.len(), 3);
    assert_eq!(schema.deps[0].edges[0].upstream.table, "raw_orders");
    assert_eq!(schema.deps[0].edges[0].downstream.table, "stg_orders");
    assert_eq!(
        schema.deps[1].edges[0].upstream.column.as_deref(),
        Some("revenue")
    );
    assert_eq!(schema.deps[1].edges[0].downstream.table, "report");
    assert_eq!(
        schema.deps[1].edges[0].downstream.column.as_deref(),
        Some("total")
    );
    assert_eq!(schema.deps[2].name.as_deref(), Some("order_pipe"));
    assert_eq!(schema.deps[2].color.as_deref(), Some("#79AD51"));
    assert_eq!(schema.deps[2].properties["owner"].value, "data-team");

    let errors: Vec<_> = lint(src)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");

    // SQL export must NOT emit constraints from Dep
    let sql = export_sql_ddl(src, SqlDialect::Postgres);
    assert!(!sql.contains("FOREIGN KEY"), "{sql}");
    assert!(!sql.contains("REFERENCES"), "{sql}");

    // Lint catches self-loop, duplicate edge, missing target, and mixed downstream in block
    let bad = r"
Table a { id int [pk] }
Table b { id int [pk] }
Dep: a.id -> a.id
Dep: a -> b
Dep: a -> b
Dep: a -> missing.col
Dep mixed {
  a -> b
  b -> a
}
";
    let bad_diags = lint(bad);
    assert!(bad_diags.iter().any(|d| d.message.contains("Self-loop")));
    assert!(
        bad_diags
            .iter()
            .any(|d| d.message.contains("Duplicate Dep edge"))
    );
    assert!(
        bad_diags
            .iter()
            .any(|d| d.message.contains("unknown table `missing`"))
    );
    assert!(
        bad_diags
            .iter()
            .any(|d| d.message.contains("same downstream table"))
    );
}

#[test]
fn records_benchmark_10k_rows_stays_fast() {
    use std::fmt::Write as _;
    let mut src = String::from(
        "Table items {\n  id int [pk]\n  name varchar\n}\n\nrecords items(id, name) {\n",
    );
    for i in 0..10_000 {
        let _ = writeln!(src, "  {i}, 'item_{i}'");
    }
    src.push_str("}\n");

    let start = std::time::Instant::now();
    let page = query_records(&src, "items", 5000, 50).expect("page");
    let elapsed = start.elapsed();
    assert_eq!(page.total_rows, 10_000);
    assert_eq!(page.rows.len(), 50);
    assert_eq!(page.rows[0][0].raw, "5000");
    // Generous budget for debug builds while proving no O(n^2) blowup
    assert!(elapsed.as_secs() < 5, "10k rows took too long: {elapsed:?}");
}
