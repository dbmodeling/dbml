//! Testes da ponte Wasm de geometria: métricas, paleta e roteamento de arestas por texto.
//!
//! Exercitam as funções Rust puras por trás dos exports (`layout_metrics`, `table_colors`,
//! `route_edges`); os wrappers `JsValue` só serializam o resultado.

use dbml_wasm::types::NodeCoordinate;
use dbml_wasm::{
    CARD_W, GROUP_PAD, HEADER_H, ROW_H, TABLE_COLORS, card_h, layout_metrics_data,
    route_edges_for_source, table_colors,
};
use std::collections::HashMap;

const SRC: &str = "Table users {\n  id int [pk]\n}\nTable posts {\n  id int [pk]\n  user_id int\n}\nRef: posts.user_id > users.id\n";

fn pos(entries: &[(&str, f32, f32)]) -> HashMap<String, NodeCoordinate> {
    entries
        .iter()
        .map(|(k, x, y)| ((*k).to_string(), NodeCoordinate { x: *x, y: *y }))
        .collect()
}

#[test]
fn metrics_mirror_layout_constants() {
    let m = layout_metrics_data();
    assert!((m.card_w - CARD_W).abs() < f32::EPSILON);
    assert!((m.header_h - HEADER_H).abs() < f32::EPSILON);
    assert!((m.row_h - ROW_H).abs() < f32::EPSILON);
    assert!((m.group_pad - GROUP_PAD).abs() < f32::EPSILON);
}

#[test]
fn metrics_reproduce_card_height_for_any_column_count() {
    let m = layout_metrics_data();
    for cols in [0_usize, 1, 7, 40] {
        let derived =
            m.header_h + m.row_h * f32::from(u8::try_from(cols).unwrap()) + m.card_footer_h;
        assert!(
            (derived - card_h(cols)).abs() < f32::EPSILON,
            "cols = {cols}"
        );
    }
}

#[test]
fn metrics_expose_enum_grid_and_routing_values() {
    let m = layout_metrics_data();
    assert!(m.enum_columns > 0);
    assert!(m.enum_gap_x > 0.0);
    assert!(m.enum_base_gap > 0.0);
    assert!(m.row_top_offset >= 0.0);
    assert!(m.route_gap > 0.0);
    assert!(m.corner_radius > 0.0);
}

#[test]
fn metrics_serialize_with_stable_field_names() {
    let json = serde_json::to_value(layout_metrics_data()).unwrap();
    for key in [
        "card_w",
        "header_h",
        "row_h",
        "group_pad",
        "card_footer_h",
        "row_top_offset",
        "enum_columns",
        "enum_gap_x",
        "enum_base_gap",
        "route_gap",
        "corner_radius",
    ] {
        assert!(json.get(key).is_some(), "campo ausente: {key}");
    }
}

#[test]
fn table_colors_equal_layout_palette() {
    let colors = table_colors();
    assert_eq!(colors.len(), TABLE_COLORS.len());
    assert!(colors.iter().zip(TABLE_COLORS).all(|(a, b)| a == b));
    assert!(colors.iter().all(|c| c.starts_with('#') && c.len() == 7));
}

#[test]
fn routes_every_ref_from_source_text() {
    let edges = route_edges_for_source(SRC, &pos(&[("users", 0.0, 0.0), ("posts", 600.0, 0.0)]));
    assert_eq!(edges.len(), 1);
    let e = &edges[0];
    assert_eq!(e.from_table, "posts");
    assert_eq!(e.to_table, "users");
    assert!(e.svg_path.starts_with('M'));
    assert!(e.points.len() >= 2);
    assert!(e.auto_path.starts_with('M'));
}

#[test]
fn route_edges_follow_positions() {
    let left = route_edges_for_source(SRC, &pos(&[("users", 0.0, 0.0), ("posts", 600.0, 0.0)]));
    let right = route_edges_for_source(SRC, &pos(&[("users", 600.0, 0.0), ("posts", 0.0, 0.0)]));
    assert!(left[0].ax > left[0].bx, "posts à direita de users");
    assert!(right[0].ax < right[0].bx, "posts à esquerda de users");
}

#[test]
fn route_edges_fill_missing_positions_with_auto_layout() {
    let partial = route_edges_for_source(SRC, &pos(&[("users", 5.0, 5.0)]));
    let empty = route_edges_for_source(SRC, &HashMap::new());
    assert_eq!(partial.len(), 1);
    assert_eq!(empty.len(), 1);
}

#[test]
fn route_edges_of_broken_source_is_empty() {
    assert!(route_edges_for_source("Table {", &HashMap::new()).is_empty());
}
