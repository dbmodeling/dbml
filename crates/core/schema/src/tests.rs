use super::*;

fn sample_schema() -> Schema {
    Schema {
        tables: vec![Table {
            name: "users".to_string(),
            columns: vec![],
            color: None,
            ..Default::default()
        }],
        refs: vec![],
        groups: vec![Group {
            name: "auth".to_string(),
            tables: vec!["users".to_string()],
            color: None,
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn table_should_return_some_when_table_exists() {
    let schema = sample_schema();
    assert_eq!(
        schema.table("users").map(|t| t.name.as_str()),
        Some("users")
    );
}

#[test]
fn table_should_return_none_when_table_missing() {
    let schema = sample_schema();
    assert_eq!(schema.table("orders"), None);
}

#[test]
fn group_of_should_return_group_when_table_is_member() {
    let schema = sample_schema();
    assert_eq!(
        schema.group_of("users").map(|g| g.name.as_str()),
        Some("auth")
    );
}

#[test]
fn group_of_should_return_none_when_table_is_ungrouped() {
    let schema = sample_schema();
    assert_eq!(schema.group_of("orders"), None);
}

#[test]
fn ref_action_roundtrips_dbml_str() {
    for &action in RefAction::ALL {
        assert_eq!(RefAction::from_dbml_str(action.as_dbml_str()), Some(action));
    }
    assert_eq!(
        RefAction::from_dbml_str("SET NULL"),
        Some(RefAction::SetNull)
    );
    assert_eq!(RefAction::from_dbml_str("unknown"), None);
}

#[test]
fn ref_kind_roundtrips_dbml_op() {
    for &kind in RefKind::ALL {
        assert_eq!(RefKind::from_dbml_op(kind.as_dbml_op()), Some(kind));
    }
    assert_eq!(RefKind::from_dbml_op("??"), None);
}

#[test]
fn endpoint_cols_falls_back_to_single_column() {
    let legacy = Endpoint {
        schema: None,
        table: "posts".to_string(),
        column: "user_id".to_string(),
        columns: Vec::new(),
    };
    assert_eq!(legacy.cols(), vec!["user_id"]);
    assert_eq!(legacy.primary_column(), "user_id");

    let composite = Endpoint {
        schema: Some("public".to_string()),
        table: "items".to_string(),
        column: "a".to_string(),
        columns: vec!["a".to_string(), "b".to_string()],
    };
    assert_eq!(composite.cols(), vec!["a", "b"]);
    assert_eq!(composite.primary_column(), "a");
}

#[test]
fn index_type_and_nullability_roundtrip() {
    for &ty in IndexType::ALL {
        assert_eq!(IndexType::from_dbml_str(ty.as_sql_str()), Some(ty));
    }
    assert_eq!(IndexType::from_dbml_str("GIN"), Some(IndexType::Gin));
    assert_eq!(IndexType::Gin.as_sql_str(), "gin");
    assert_eq!(IndexType::from_dbml_str("unknown"), None);
    assert!(Nullability::NotNull.is_not_null());
    assert!(!Nullability::Nullable.is_not_null());
    assert!(!Nullability::Unspecified.is_not_null());
}

#[test]
fn index_def_formats_canonical_dbml_line() {
    let single = IndexDef {
        columns: vec![IndexColumn::Column("email".to_string())],
        unique: false,
        pk: false,
        name: None,
        index_type: None,
    };
    assert_eq!(single.to_dbml_line(), "email");
    assert!(single.references_column("email"));
    assert!(!single.references_column("id"));

    let composite = IndexDef {
        columns: vec![
            IndexColumn::Column("tenant_id".to_string()),
            IndexColumn::Column("email".to_string()),
        ],
        unique: true,
        pk: false,
        name: Some("idx_tenant_email".to_string()),
        index_type: Some(IndexType::BTree),
    };
    assert_eq!(
        composite.to_dbml_line(),
        "(tenant_id, email) [unique, type: btree, name: 'idx_tenant_email']"
    );
}

#[test]
fn schema_table_by_distinguishes_same_name_across_schemas() {
    let schema = Schema {
        tables: vec![
            Table {
                schema: Some("auth".into()),
                name: "users".into(),
                ..Default::default()
            },
            Table {
                schema: Some("billing".into()),
                name: "users".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    assert_eq!(
        schema.table("auth.users").map(Table::qualified_name),
        Some("auth.users".into())
    );
    assert_eq!(
        schema.table("billing.users").map(Table::qualified_name),
        Some("billing.users".into())
    );
    assert_eq!(schema.table_by(Some("audit"), "users"), None);
}

#[test]
fn neighborhood_computes_1_hop_2_hop_and_self_refs() {
    let ep = |t: &str, c: &str| Endpoint {
        table: t.into(),
        column: c.into(),
        ..Default::default()
    };
    let r = |ft: &str, fc: &str, tt: &str, tc: &str| Ref {
        from: ep(ft, fc),
        to: ep(tt, tc),
        kind: RefKind::ManyToOne,
        ..Default::default()
    };
    let schema = Schema {
        tables: ["users", "orders", "order_items", "products", "audit_logs"]
            .into_iter()
            .map(|n| Table {
                name: n.into(),
                ..Default::default()
            })
            .collect(),
        refs: vec![
            r("orders", "user_id", "users", "id"), // 0: orders -> users
            r("order_items", "order_id", "orders", "id"), // 1: order_items -> orders
            r("order_items", "product_id", "products", "id"), // 2: order_items -> products
            r("users", "manager_id", "users", "id"), // 3: self-ref on users
        ],
        ..Default::default()
    };

    let seeds = HashSet::from(["users".to_string()]);
    let hop1 = schema.neighborhood(&seeds, 1);
    assert_eq!(
        hop1.tables,
        HashSet::from(["users".to_string(), "orders".to_string()])
    );
    assert_eq!(hop1.ref_indices, HashSet::from([0, 3]));

    let hop2 = schema.neighborhood(&seeds, 2);
    assert_eq!(
        hop2.tables,
        HashSet::from([
            "users".to_string(),
            "orders".to_string(),
            "order_items".to_string()
        ])
    );
    assert_eq!(hop2.ref_indices, HashSet::from([0, 1, 3]));
    assert!(!hop2.tables.contains("audit_logs"));
}
