#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::*;
use crate::{IndexType, Nullability, RefAction, RefKind};

fn col(name: &str, ty: &str) -> Column {
    Column {
        name: name.into(),
        ty: ty.into(),
        ..Default::default()
    }
}

fn table(name: &str, columns: Vec<Column>) -> Table {
    Table {
        name: name.into(),
        columns,
        ..Default::default()
    }
}

fn schema_with(tables: Vec<Table>) -> Schema {
    Schema {
        tables,
        ..Default::default()
    }
}

fn endpoint(table: &str, column: &str) -> Endpoint {
    Endpoint {
        schema: None,
        table: table.into(),
        column: column.into(),
        columns: vec![column.into()],
    }
}

fn fk_ref(from: (&str, &str), to: (&str, &str)) -> Ref {
    Ref {
        from: endpoint(from.0, from.1),
        to: endpoint(to.0, to.1),
        kind: RefKind::ManyToOne,
        ..Default::default()
    }
}

fn index(cols: &[&str], name: Option<&str>) -> IndexDef {
    IndexDef {
        columns: cols
            .iter()
            .map(|c| IndexColumn::Column((*c).into()))
            .collect(),
        name: name.map(Into::into),
        ..Default::default()
    }
}

fn enum_def(name: &str, values: &[&str]) -> EnumDef {
    EnumDef {
        schema: None,
        name: name.into(),
        values: values
            .iter()
            .map(|v| EnumValue {
                name: (*v).into(),
                note: None,
            })
            .collect(),
    }
}

type ColumnMutation = Box<dyn Fn(&mut Column)>;

fn modified_table(diff: &SchemaDiff) -> &TableModified {
    match diff.tables.as_slice() {
        [TableChange::Modified(m)] => m,
        other => panic!("esperava uma tabela Modified, veio {other:?}"),
    }
}

// ---------- identidade / vazio ----------

#[test]
fn identical_schemas_yield_empty_diff() {
    let mut s = schema_with(vec![table("users", vec![col("id", "int")])]);
    s.refs.push(fk_ref(("posts", "user_id"), ("users", "id")));
    s.enums.push(enum_def("role", &["admin", "user"]));
    let diff = diff_schemas(&s, &s.clone());
    assert!(diff.is_empty());
    assert_eq!(diff.summary(), DiffSummary::default());
    assert_eq!(diff.summary().total(), 0);
}

#[test]
fn empty_schemas_yield_empty_diff() {
    assert!(diff_schemas(&Schema::default(), &Schema::default()).is_empty());
}

// ---------- tabelas ----------

#[test]
fn table_added() {
    let base = Schema::default();
    let head = schema_with(vec![table("users", vec![col("id", "int")])]);
    let diff = diff_schemas(&base, &head);
    assert_eq!(
        diff.tables,
        vec![TableChange::Added(table("users", vec![col("id", "int")]))]
    );
    assert!(!diff.is_empty());
    assert_eq!(
        diff.summary(),
        DiffSummary {
            added: 1,
            removed: 0,
            modified: 0
        }
    );
}

#[test]
fn table_removed() {
    let base = schema_with(vec![table("users", vec![])]);
    let diff = diff_schemas(&base, &Schema::default());
    assert_eq!(
        diff.tables,
        vec![TableChange::Removed(table("users", vec![]))]
    );
    assert_eq!(diff.summary().removed, 1);
}

#[test]
fn table_props_modified() {
    let base = schema_with(vec![table("users", vec![])]);
    let mut head_table = table("users", vec![]);
    head_table.note = Some("contas".into());
    head_table.color = Some("#ff0000".into());
    let diff = diff_schemas(&base, &schema_with(vec![head_table]));
    let m = modified_table(&diff);
    let props = m.props.as_ref().expect("props mudou");
    assert_eq!(props.before, TableProps::default());
    assert_eq!(props.after.note.as_deref(), Some("contas"));
    assert_eq!(props.after.color.as_deref(), Some("#ff0000"));
    assert!(m.columns.is_empty() && m.indexes.is_empty());
    assert_eq!(diff.summary().modified, 1);
}

#[test]
fn same_table_name_in_different_schemas_are_distinct() {
    let mut a = table("users", vec![]);
    a.schema = Some("auth".into());
    let mut b = table("users", vec![]);
    b.schema = Some("billing".into());
    let diff = diff_schemas(&schema_with(vec![a.clone()]), &schema_with(vec![b.clone()]));
    assert_eq!(
        diff.tables,
        vec![TableChange::Removed(a), TableChange::Added(b)]
    );
}

#[test]
fn table_rename_is_removed_plus_added() {
    let base = schema_with(vec![table("users", vec![col("id", "int")])]);
    let head = schema_with(vec![table("accounts", vec![col("id", "int")])]);
    let diff = diff_schemas(&base, &head);
    assert_eq!(
        diff.tables,
        vec![
            TableChange::Removed(table("users", vec![col("id", "int")])),
            TableChange::Added(table("accounts", vec![col("id", "int")])),
        ]
    );
    assert_eq!(diff.summary().added, 1);
    assert_eq!(diff.summary().removed, 1);
    assert_eq!(diff.summary().modified, 0);
}

// ---------- colunas ----------

#[test]
fn column_added_and_removed() {
    let base = schema_with(vec![table(
        "users",
        vec![col("id", "int"), col("old", "text")],
    )]);
    let head = schema_with(vec![table(
        "users",
        vec![col("id", "int"), col("email", "text")],
    )]);
    let diff = diff_schemas(&base, &head);
    let m = modified_table(&diff);
    assert!(m.props.is_none());
    assert_eq!(
        m.columns,
        vec![
            Change::Removed(col("old", "text")),
            Change::Added(col("email", "text")),
        ]
    );
    assert_eq!(diff.summary().added, 1);
    assert_eq!(diff.summary().removed, 1);
    assert_eq!(diff.summary().modified, 0);
}

#[test]
fn column_type_modified() {
    let base = schema_with(vec![table("users", vec![col("age", "int")])]);
    let head = schema_with(vec![table("users", vec![col("age", "bigint")])]);
    let diff = diff_schemas(&base, &head);
    assert_eq!(
        modified_table(&diff).columns,
        vec![Change::Modified {
            before: col("age", "int"),
            after: col("age", "bigint"),
        }]
    );
    assert_eq!(diff.summary().modified, 1);
}

#[test]
fn column_flags_each_trigger_modified() {
    let variants: Vec<ColumnMutation> = vec![
        Box::new(|c| c.pk = true),
        Box::new(|c| c.not_null = true),
        Box::new(|c| c.unique = true),
        Box::new(|c| c.increment = true),
        Box::new(|c| c.default_value = Some("0".into())),
        Box::new(|c| c.nullability = Nullability::Nullable),
        Box::new(|c| c.note = Some("n".into())),
        Box::new(|c| c.check = Some("x > 0".into())),
    ];
    for mutate in variants {
        let before = col("x", "int");
        let mut after = before.clone();
        mutate(&mut after);
        let diff = diff_schemas(
            &schema_with(vec![table("t", vec![before.clone()])]),
            &schema_with(vec![table("t", vec![after.clone()])]),
        );
        assert_eq!(
            modified_table(&diff).columns,
            vec![Change::Modified { before, after }]
        );
    }
}

#[test]
fn column_fk_flag_alone_is_not_a_modification() {
    let before = col("user_id", "int");
    let mut after = before.clone();
    after.fk = true;
    let diff = diff_schemas(
        &schema_with(vec![table("posts", vec![before])]),
        &schema_with(vec![table("posts", vec![after])]),
    );
    assert!(diff.is_empty());
}

#[test]
fn column_rename_is_removed_plus_added() {
    let base = schema_with(vec![table("t", vec![col("a", "int")])]);
    let head = schema_with(vec![table("t", vec![col("b", "int")])]);
    let diff = diff_schemas(&base, &head);
    assert_eq!(
        modified_table(&diff).columns,
        vec![
            Change::Removed(col("a", "int")),
            Change::Added(col("b", "int"))
        ]
    );
}

#[test]
fn column_reorder_alone_is_not_a_change() {
    let base = schema_with(vec![table("t", vec![col("a", "int"), col("b", "int")])]);
    let head = schema_with(vec![table("t", vec![col("b", "int"), col("a", "int")])]);
    assert!(diff_schemas(&base, &head).is_empty());
}

// ---------- índices ----------

#[test]
fn index_added_removed_modified() {
    let mut base_t = table("users", vec![]);
    base_t.indexes = vec![
        index(&["email"], Some("idx_email")),
        index(&["a"], Some("idx_gone")),
    ];
    let mut head_t = table("users", vec![]);
    let mut changed = index(&["email"], Some("idx_email"));
    changed.unique = true;
    changed.index_type = Some(IndexType::Hash);
    head_t.indexes = vec![changed.clone(), index(&["b"], Some("idx_new"))];

    let diff = diff_schemas(&schema_with(vec![base_t]), &schema_with(vec![head_t]));
    assert_eq!(
        modified_table(&diff).indexes,
        vec![
            Change::Modified {
                before: index(&["email"], Some("idx_email")),
                after: changed,
            },
            Change::Removed(index(&["a"], Some("idx_gone"))),
            Change::Added(index(&["b"], Some("idx_new"))),
        ]
    );
    assert_eq!(diff.summary().added, 1);
    assert_eq!(diff.summary().removed, 1);
    assert_eq!(diff.summary().modified, 1);
}

#[test]
fn anonymous_index_matches_by_columns() {
    let mut base_t = table("t", vec![]);
    base_t.indexes = vec![index(&["a", "b"], None)];
    let mut head_t = table("t", vec![]);
    let mut changed = index(&["a", "b"], None);
    changed.unique = true;
    head_t.indexes = vec![changed.clone()];
    let diff = diff_schemas(&schema_with(vec![base_t]), &schema_with(vec![head_t]));
    assert_eq!(
        modified_table(&diff).indexes,
        vec![Change::Modified {
            before: index(&["a", "b"], None),
            after: changed
        }]
    );
}

#[test]
fn index_rename_is_removed_plus_added() {
    let mut base_t = table("t", vec![]);
    base_t.indexes = vec![index(&["a"], Some("old"))];
    let mut head_t = table("t", vec![]);
    head_t.indexes = vec![index(&["a"], Some("new"))];
    let diff = diff_schemas(&schema_with(vec![base_t]), &schema_with(vec![head_t]));
    assert_eq!(
        modified_table(&diff).indexes,
        vec![
            Change::Removed(index(&["a"], Some("old"))),
            Change::Added(index(&["a"], Some("new"))),
        ]
    );
}

// ---------- enums ----------

#[test]
fn enum_added_and_removed() {
    let base = Schema {
        enums: vec![enum_def("gone", &["x"])],
        ..Default::default()
    };
    let head = Schema {
        enums: vec![enum_def("role", &["admin"])],
        ..Default::default()
    };
    let diff = diff_schemas(&base, &head);
    assert_eq!(
        diff.enums,
        vec![
            EnumChange::Removed(enum_def("gone", &["x"])),
            EnumChange::Added(enum_def("role", &["admin"])),
        ]
    );
    assert!(!diff.is_empty());
    assert_eq!(diff.summary().added, 1);
    assert_eq!(diff.summary().removed, 1);
}

#[test]
fn enum_values_added_removed_modified() {
    let mut base_enum = enum_def("role", &["admin", "guest", "user"]);
    base_enum.values[2].note = Some("padrao".into());
    let mut head_enum = enum_def("role", &["admin", "user", "owner"]);
    head_enum.values[1].note = Some("comum".into());
    let base = Schema {
        enums: vec![base_enum],
        ..Default::default()
    };
    let head = Schema {
        enums: vec![head_enum],
        ..Default::default()
    };
    let diff = diff_schemas(&base, &head);
    let [EnumChange::Modified(m)] = diff.enums.as_slice() else {
        panic!("esperava enum Modified, veio {:?}", diff.enums);
    };
    assert_eq!(m.name, "role");
    assert_eq!(m.values.len(), 3);
    assert!(matches!(&m.values[0], Change::Removed(v) if v.name == "guest"));
    assert!(matches!(
        &m.values[1],
        Change::Modified { before, after }
            if before.name == "user"
                && before.note.as_deref() == Some("padrao")
                && after.note.as_deref() == Some("comum")
    ));
    assert!(matches!(&m.values[2], Change::Added(v) if v.name == "owner"));
    assert_eq!(
        diff.summary(),
        DiffSummary {
            added: 1,
            removed: 1,
            modified: 1
        }
    );
}

#[test]
fn enum_rename_is_removed_plus_added() {
    let base = Schema {
        enums: vec![enum_def("role", &["a"])],
        ..Default::default()
    };
    let head = Schema {
        enums: vec![enum_def("kind", &["a"])],
        ..Default::default()
    };
    let diff = diff_schemas(&base, &head);
    assert_eq!(diff.enums.len(), 2);
    assert!(matches!(&diff.enums[0], EnumChange::Removed(e) if e.name == "role"));
    assert!(matches!(&diff.enums[1], EnumChange::Added(e) if e.name == "kind"));
}

// ---------- refs ----------

#[test]
fn ref_added_and_removed() {
    let r_old = fk_ref(("posts", "author_id"), ("users", "id"));
    let r_new = fk_ref(("posts", "user_id"), ("users", "id"));
    let base = Schema {
        refs: vec![r_old.clone()],
        ..Default::default()
    };
    let head = Schema {
        refs: vec![r_new.clone()],
        ..Default::default()
    };
    let diff = diff_schemas(&base, &head);
    assert_eq!(
        diff.refs,
        vec![Change::Removed(r_old), Change::Added(r_new)]
    );
    assert_eq!(diff.summary().added, 1);
    assert_eq!(diff.summary().removed, 1);
}

#[test]
fn ref_kind_and_actions_modified() {
    let before = fk_ref(("posts", "user_id"), ("users", "id"));
    let mut after = before.clone();
    after.kind = RefKind::OneToOne;
    after.on_delete = Some(RefAction::Cascade);
    after.on_update = Some(RefAction::Restrict);
    let diff = diff_schemas(
        &Schema {
            refs: vec![before.clone()],
            ..Default::default()
        },
        &Schema {
            refs: vec![after.clone()],
            ..Default::default()
        },
    );
    assert_eq!(diff.refs, vec![Change::Modified { before, after }]);
    assert_eq!(diff.summary().modified, 1);
}

#[test]
fn ref_matches_by_endpoint_columns_not_legacy_column_field() {
    // `columns` vazio + `column` preenchido equivale a `columns = [column]`.
    let legacy = Ref {
        from: Endpoint {
            schema: None,
            table: "posts".into(),
            column: "user_id".into(),
            columns: Vec::new(),
        },
        ..fk_ref(("posts", "user_id"), ("users", "id"))
    };
    let modern = fk_ref(("posts", "user_id"), ("users", "id"));
    let diff = diff_schemas(
        &Schema {
            refs: vec![legacy],
            ..Default::default()
        },
        &Schema {
            refs: vec![modern],
            ..Default::default()
        },
    );
    assert!(diff.is_empty());
}

// ---------- determinismo / serde ----------

#[test]
fn order_is_base_first_then_head_only() {
    let base = schema_with(vec![table("b", vec![]), table("a", vec![])]);
    let head = schema_with(vec![
        table("z", vec![]),
        table("a", vec![]),
        table("y", vec![]),
    ]);
    let diff = diff_schemas(&base, &head);
    let names: Vec<String> = diff
        .tables
        .iter()
        .map(|t| match t {
            TableChange::Added(t) | TableChange::Removed(t) => t.name.clone(),
            TableChange::Modified(m) => m.name.clone(),
        })
        .collect();
    assert_eq!(names, vec!["b", "z", "y"]);
}

#[test]
fn diff_is_deterministic_and_serializes_stably() {
    let base = schema_with(vec![
        table("users", vec![col("id", "int"), col("age", "int")]),
        table("old", vec![]),
    ]);
    let mut head = schema_with(vec![
        table("users", vec![col("id", "int"), col("age", "bigint")]),
        table("new", vec![]),
    ]);
    head.refs.push(fk_ref(("new", "u"), ("users", "id")));
    let first = diff_schemas(&base, &head);
    let second = diff_schemas(&base, &head);
    assert_eq!(first, second);
    let a = serde_json::to_string(&first).expect("serializa");
    let b = serde_json::to_string(&second).expect("serializa");
    assert_eq!(a, b);
    assert!(a.contains("\"kind\":\"modified\""));
    assert!(a.contains("\"kind\":\"added\""));
    assert!(a.contains("\"kind\":\"removed\""));
}

#[test]
fn diff_roundtrips_through_json() {
    let base = schema_with(vec![table("a", vec![col("x", "int")])]);
    let head = schema_with(vec![table("a", vec![col("x", "text")])]);
    let diff = diff_schemas(&base, &head);
    let json = serde_json::to_string(&diff).expect("serializa");
    let back: SchemaDiff = serde_json::from_str(&json).expect("desserializa");
    assert_eq!(diff, back);
}

// ---------- direção das refs ----------

#[test]
fn ref_written_from_the_other_side_is_the_same_ref() {
    let forward = fk_ref(("posts", "user_id"), ("users", "id"));
    let backward = Ref {
        from: forward.to.clone(),
        to: forward.from.clone(),
        kind: RefKind::OneToMany,
        ..forward.clone()
    };
    let of = |r: &Ref| Schema {
        refs: vec![r.clone()],
        ..Schema::default()
    };
    assert!(diff_schemas(&of(&forward), &of(&backward)).is_empty());
}

#[test]
fn inverting_who_holds_the_key_is_a_different_ref() {
    let before = fk_ref(("a", "y"), ("b", "id"));
    let after = Ref {
        kind: RefKind::OneToMany,
        ..before.clone()
    };
    let of = |r: &Ref| Schema {
        refs: vec![r.clone()],
        ..Schema::default()
    };
    assert_eq!(
        diff_schemas(&of(&before), &of(&after)).refs,
        vec![Change::Removed(before), Change::Added(after)]
    );
}

// ---------- projeção física ----------

#[test]
fn physical_ignores_what_the_database_does_not_store() {
    let base = schema_with(vec![table("users", vec![col("id", "int")])]);
    let mut head = base.clone();
    head.project_note = Some("projeto".into());
    head.tables[0].note = Some("contas".into());
    head.tables[0].color = Some("#ff0000".into());
    head.tables[0].alias = Some("u".into());
    head.tables[0].record_count = 3;
    head.tables[0].columns[0].note = Some("chave".into());
    head.tables[0].columns[0].nullability = Nullability::Nullable;
    head.tables[0].columns[0].default_value = Some("null".into());
    head.refs.push(Ref {
        kind: RefKind::ManyToMany,
        ..fk_ref(("a", "x"), ("b", "y"))
    });
    assert!(!diff_schemas(&base, &head).is_empty());
    assert!(diff_schemas(&crate::physical(&base), &crate::physical(&head)).is_empty());
}

#[test]
fn physical_unifies_key_and_unique_spellings() {
    let mut flags = table("t", vec![col("a", "int"), col("b", "int"), col("c", "int")]);
    flags.columns[0].pk = true;
    flags.columns[1].pk = true;
    flags.columns[2].unique = true;
    let mut block = table("t", vec![col("a", "int"), col("b", "int"), col("c", "int")]);
    block.columns[0].not_null = true;
    block.indexes = vec![
        IndexDef {
            pk: true,
            ..index(&["a", "b"], None)
        },
        IndexDef {
            unique: true,
            ..index(&["c"], None)
        },
    ];
    let (a, b) = (schema_with(vec![flags]), schema_with(vec![block]));
    assert!(diff_schemas(&crate::physical(&a), &crate::physical(&b)).is_empty());
}

#[test]
fn physical_orients_refs_and_drops_the_default_action() {
    let forward = fk_ref(("posts", "user_id"), ("users", "id"));
    let schema = Schema {
        refs: vec![Ref {
            from: forward.to.clone(),
            to: forward.from.clone(),
            kind: RefKind::OneToMany,
            on_delete: Some(RefAction::NoAction),
            ..forward.clone()
        }],
        ..Schema::default()
    };
    let projected = crate::physical(&schema);
    assert_eq!(
        projected.refs,
        vec![Ref {
            name: Some("fk_posts_user_id_users".into()),
            ..forward
        }]
    );
}

// ---------- mudanças destrutivas ----------

#[test]
fn destructive_changes_name_the_affected_object() {
    let mut required = col("cpf", "text");
    required.not_null = true;
    let base = Schema {
        enums: vec![enum_def("role", &["admin", "guest"])],
        ..schema_with(vec![
            table("old", vec![]),
            table(
                "users",
                vec![col("legacy", "int"), col("nome", "varchar(80)")],
            ),
        ])
    };
    let head = Schema {
        enums: vec![enum_def("role", &["admin"])],
        ..schema_with(vec![table(
            "users",
            vec![col("nome", "varchar(40)"), required],
        )])
    };
    let found: Vec<(DestructiveKind, String)> = destructive_changes(&diff_schemas(&base, &head))
        .into_iter()
        .map(|d| (d.kind, d.target))
        .collect();
    assert_eq!(
        found,
        vec![
            (DestructiveKind::TableDropped, "old".into()),
            (DestructiveKind::ColumnDropped, "users.legacy".into()),
            (DestructiveKind::TypeNarrowed, "users.nome".into()),
            (DestructiveKind::NotNullWithoutDefault, "users.cpf".into()),
            (DestructiveKind::EnumValueRemoved, "role.guest".into()),
        ]
    );
}

#[test]
fn narrowing_compares_capacity_not_spelling() {
    use super::destructive::is_narrowing;
    for (before, after) in [
        ("int", "integer"),
        ("int", "bigint"),
        ("int", "decimal"),
        ("int", "decimal(12,2)"),
        ("varchar(10)", "varchar(20)"),
        ("varchar(10)", "text"),
        ("int", "text"),
        ("decimal(10,2)", "decimal(12,2)"),
    ] {
        assert!(!is_narrowing(before, after), "{before} -> {after}");
    }
    for (before, after) in [
        ("bigint", "int"),
        ("text", "varchar(20)"),
        ("text", "int"),
        ("decimal(10,2)", "decimal(10,4)"),
        ("int", "decimal(10,2)"),
        ("timestamp", "date"),
    ] {
        assert!(is_narrowing(before, after), "{before} -> {after}");
    }
}
