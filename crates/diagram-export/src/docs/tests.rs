use super::*;
use schema::{EnumDef, EnumValue, Group, IndexColumn, IndexDef, IndexType, RefAction};

fn sample_schema() -> Schema {
    Schema {
        project_note: Some("Core e-commerce schema".into()),
        tables: vec![
            Table {
                name: "users".into(),
                note: Some("Registered accounts".into()),
                columns: vec![
                    Column {
                        name: "id".into(),
                        ty: "uuid".into(),
                        pk: true,
                        not_null: true,
                        ..Default::default()
                    },
                    Column {
                        name: "email".into(),
                        ty: "varchar(255)".into(),
                        unique: true,
                        not_null: true,
                        note: Some("Primary login <email>".into()),
                        ..Default::default()
                    },
                ],
                indexes: vec![IndexDef {
                    columns: vec![IndexColumn::Column("email".into())],
                    unique: true,
                    pk: false,
                    name: Some("uq_users_email".into()),
                    index_type: Some(IndexType::BTree),
                }],
                ..Default::default()
            },
            Table {
                name: "orders".into(),
                columns: vec![
                    Column {
                        name: "id".into(),
                        ty: "int".into(),
                        pk: true,
                        ..Default::default()
                    },
                    Column {
                        name: "user_id".into(),
                        ty: "uuid".into(),
                        fk: true,
                        not_null: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ],
        refs: vec![Ref {
            from: schema::Endpoint {
                table: "orders".into(),
                column: "user_id".into(),
                ..Default::default()
            },
            to: schema::Endpoint {
                table: "users".into(),
                column: "id".into(),
                ..Default::default()
            },
            kind: RefKind::ManyToOne,
            on_delete: Some(RefAction::Cascade),
            ..Default::default()
        }],
        groups: vec![Group {
            name: "core".into(),
            tables: vec!["users".into(), "orders".into()],
            color: None,
            ..Default::default()
        }],
        enums: vec![EnumDef {
            schema: None,
            name: "order_status".into(),
            values: vec![EnumValue {
                name: "paid".into(),
                note: Some("Settled".into()),
            }],
        }],
        ..Default::default()
    }
}

#[test]
fn markdown_includes_index_mermaid_notes_indexes_refs_and_enums() {
    let s = sample_schema();
    let md = to_markdown(&s, "Shop Docs");
    assert!(md.starts_with("# Shop Docs\n"));
    assert!(md.contains("> Core e-commerce schema"));
    assert!(md.contains("## Table Index"));
    assert!(md.contains("```mermaid\nerDiagram"));
    assert!(md.contains("> Registered accounts"));
    assert!(md.contains("Primary login <email>"));
    assert!(md.contains("uq_users_email"));
    assert!(md.contains("ON DELETE cascade"));
    assert!(md.contains("## Enums"));
    assert!(md.contains("| `paid` | Settled |"));
    // Deterministic
    assert_eq!(md, to_markdown(&s, "Shop Docs"));
}

#[test]
fn html_is_self_contained_escapes_notes_and_embeds_svg() {
    let s = sample_schema();
    let html = to_html(&s, "<svg id=\"er\"></svg>", "Shop <Docs>");
    assert!(html.contains("<title>Shop &lt;Docs&gt;</title>"));
    assert!(html.contains("Primary login &lt;email&gt;"));
    assert!(html.contains("<svg id=\"er\"></svg>"));
    assert!(html.contains("id=\"doc-search\""));
    assert!(!html.contains("https://"));
    assert!(!html.contains("http://"));
    assert_eq!(html, to_html(&s, "<svg id=\"er\"></svg>", "Shop <Docs>"));
}

#[test]
fn docs_show_column_and_group_properties() {
    let prop = |key: &str, value: &str| {
        let p = schema::CustomProperty {
            key: key.into(),
            value: value.into(),
            ..Default::default()
        };
        std::collections::BTreeMap::from([(key.to_string(), p)])
    };
    let schema = Schema {
        tables: vec![Table {
            name: "users".into(),
            columns: vec![Column {
                name: "id".into(),
                ty: "int".into(),
                properties: prop("pii", "true"),
                ..Default::default()
            }],
            ..Default::default()
        }],
        groups: vec![Group {
            name: "g".into(),
            tables: vec!["users".into()],
            properties: prop("team", "growth"),
            ..Default::default()
        }],
        ..Default::default()
    };
    let md = to_markdown(&schema, "t");
    let html = to_html(&schema, "", "t");
    for expected in ["pii = true", "team = growth"] {
        assert!(md.contains(expected), "{expected}: {md}");
        assert!(html.contains(expected), "{expected}");
    }
}
