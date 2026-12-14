//! Geometria da cena: auto-layout, roteamento ortogonal de arestas e caixas de grupos.

use crate::constants;
use crate::types::{
    EnumVisual, GroupBox, LayoutMetrics, NodeCoordinate, RoutedEdge, RoutedLineageEdge,
    SceneGeometry, TableVisual,
};
use layout::{CARD_W, GROUP_PAD, HEADER_H, ROW_H, TABLE_COLORS, card_h};
use schema::{ColumnSlot, Schema};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// Métricas canônicas de geometria (a fonte única para qualquer renderer).
#[must_use]
pub fn layout_metrics_data() -> LayoutMetrics {
    LayoutMetrics {
        card_w: CARD_W,
        header_h: HEADER_H,
        row_h: ROW_H,
        group_pad: GROUP_PAD,
        card_footer_h: card_h(0) - HEADER_H,
        row_top_offset: constants::ROW_TOP_OFFSET,
        enum_columns: constants::ENUM_GRID_COLUMNS,
        enum_gap_x: constants::ENUM_GAP_X,
        enum_base_gap: constants::ENUM_BASE_GAP,
        route_gap: constants::ROUTE_GAP,
        corner_radius: constants::EDGE_CORNER_RADIUS,
    }
}

/// Paleta canônica de cores de tabelas e grupos (`#rrggbb`).
#[must_use]
pub fn table_colors() -> Vec<String> {
    TABLE_COLORS.iter().map(|c| (*c).to_string()).collect()
}

/// Roteia as `Ref`s de `source` para as `positions` dadas. Tabelas sem posição usam o slot do
/// auto-layout (como `Session::route_edges`); texto sem tabelas válidas devolve lista vazia.
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn route_edges_for_source(
    source: &str,
    positions: &HashMap<String, NodeCoordinate>,
) -> Vec<RoutedEdge> {
    let schema = dbml_analysis::analyze(source);
    let complete = schema
        .tables
        .iter()
        .all(|t| positions.contains_key(&t.qualified_name()));
    if complete {
        return route_edges_internal(&schema, positions);
    }
    let mut merged = auto_layout_schema(&schema);
    merged.extend(positions.iter().map(|(k, v)| (k.clone(), *v)));
    route_edges_internal(&schema, &merged)
}

/// Cor padrão de um grupo sem `color`: paleta fixa pela posição do grupo (idêntico a `canvas.rs`).
#[must_use]
pub fn group_color(schema: &Schema, group: &str) -> String {
    let i = schema
        .groups
        .iter()
        .position(|g| g.name == group)
        .unwrap_or(0);
    TABLE_COLORS[i % TABLE_COLORS.len()].to_string()
}

/// Auto-layout oficial compartilhado com `crates/app/src/canvas.rs` via `layout::compute_diagram_positions`.
/// Respeita clusters de `TableGroup` via `layout::clustered` ou camadas via `layout::layered`.
#[must_use]
pub fn auto_layout_schema(schema: &Schema) -> HashMap<String, NodeCoordinate> {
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
            let from = r.from.qualified_table();
            let to = r.to.qualified_table();
            Some((idx(&from)?, idx(&to)?))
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
    let pos = layout::compute_diagram_positions(&col_counts, &edges, clusters.as_deref());
    schema
        .tables
        .iter()
        .zip(pos)
        .map(|(t, p)| (t.qualified_name(), NodeCoordinate { x: p.x, y: p.y }))
        .collect()
}

/// Garante uma posição para cada tabela do schema (origem se faltar).
///
/// Invariante central do cálculo da cena: nenhum acesso posterior precisa indexar o mapa, que
/// com `panic = "abort"` derrubaria o módulo Wasm inteiro.
pub(crate) fn ensure_positions(pos: &mut HashMap<String, NodeCoordinate>, schema: &Schema) {
    for t in &schema.tables {
        pos.entry(t.qualified_name())
            .or_insert(NodeCoordinate { x: 0.0, y: 0.0 });
    }
}

/// Folga mínima entre cartões reposicionados para evitar sobreposição.
const PLACE_GAP: f32 = 40.0;

/// Gera a string de path SVG (`M ... L ... Q ...`) para uma polilinha ortogonal com cantos arredondados
/// em coordenadas de mundo (`z = 1.0`, raio `8.0`), usando a matemática exata de `polyline()` de `canvas.rs`.
#[must_use]
pub fn build_rounded_svg_path(pts: &[layout::Pos]) -> String {
    let Some(first) = pts.first() else {
        return String::new();
    };
    if pts.len() == 1 {
        return format!("M {:.2} {:.2}", first.x, first.y);
    }
    let mut d = format!("M {:.2} {:.2}", first.x, first.y);
    for w in pts.windows(3) {
        let (p, c, n) = (w[0], w[1], w[2]);
        let (l1, l2) = (
            (c.x - p.x).abs() + (c.y - p.y).abs(),
            (n.x - c.x).abs() + (n.y - c.y).abs(),
        );
        let r = constants::EDGE_CORNER_RADIUS.min(l1 / 2.0).min(l2 / 2.0);
        if r < 0.5 {
            let _ = write!(d, " L {:.2} {:.2}", c.x, c.y);
            continue;
        }
        let d_in = ((c.x - p.x) / l1.max(0.001), (c.y - p.y) / l1.max(0.001));
        let d_out = ((n.x - c.x) / l2.max(0.001), (n.y - c.y) / l2.max(0.001));
        let start_corner = (c.x - d_in.0 * r, c.y - d_in.1 * r);
        let end_corner = (c.x + d_out.0 * r, c.y + d_out.1 * r);
        let _ = write!(
            d,
            " L {:.2} {:.2} Q {:.2} {:.2} {:.2} {:.2}",
            start_corner.0, start_corner.1, c.x, c.y, end_corner.0, end_corner.1
        );
    }
    if let Some(last) = pts.last() {
        let _ = write!(d, " L {:.2} {:.2}", last.x, last.y);
    }
    d
}

/// Altura da âncora de `column` no cartão de `t` em `p`: a linha da coluna, ou o cabeçalho se o
/// nível de detalhe a esconde. `None` se a coluna não existe.
fn column_anchor_y(t: &schema::Table, p: NodeCoordinate, column: &str) -> Option<f32> {
    Some(match t.column_slot(column)? {
        ColumnSlot::Row(i) => p.y + HEADER_H + constants::ROW_TOP_OFFSET + ROW_H * (i as f32 + 0.5),
        ColumnSlot::Hidden => p.y + HEADER_H * 0.5,
    })
}

/// Roteia ortogonalmente todas as arestas (`Ref`) do `schema` para as `pos` dadas, desviando dos
/// cartões das demais tabelas. Tabela sem posição em `pos` cai na origem (nunca indexa o mapa:
/// com `panic = "abort"` um acesso inválido derrubaria o módulo Wasm).
///
/// Não reanalisa nada nem calcula layout/grupos/enums: é a parte barata, chamada a cada quadro
/// durante o arrasto (ver `Session::route_edges`).
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn route_edges_internal(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
) -> Vec<RoutedEdge> {
    let origin = NodeCoordinate { x: 0.0, y: 0.0 };
    // retângulos calculados uma única vez; cada aresta filtra os seus dois extremos
    let table_rects: Vec<(String, layout::Rect)> = schema
        .tables
        .iter()
        .map(|t| {
            let q = t.qualified_name();
            let p = pos.get(&q).copied().unwrap_or(origin);
            let rect = layout::Rect {
                x: p.x,
                y: p.y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            };
            (q, rect)
        })
        .collect();
    let mut edges = Vec::new();
    for r in &schema.refs {
        let from_q = r.from.qualified_table();
        let to_q = r.to.qualified_table();
        let Some(ft) = schema.table(&from_q) else {
            continue;
        };
        let Some(tt) = schema.table(&to_q) else {
            continue;
        };
        let source_key = ft.qualified_name();
        let target_key = tt.qualified_name();
        let p_a = pos.get(&source_key).copied().unwrap_or(origin);
        let p_b = pos.get(&target_key).copied().unwrap_or(origin);
        let (Some(ay), Some(by)) = (
            column_anchor_y(ft, p_a, &r.from.column),
            column_anchor_y(tt, p_b, &r.to.column),
        ) else {
            continue;
        };

        // Lado de saída/entrada: +1 borda direita, -1 esquerda
        let (sa, sb) = if p_a.x + CARD_W < p_b.x {
            (1.0, -1.0)
        } else if p_b.x + CARD_W < p_a.x {
            (-1.0, 1.0)
        } else {
            (1.0, 1.0)
        };
        let ax = if sa > 0.0 { p_a.x + CARD_W } else { p_a.x };
        let bx = if sb > 0.0 { p_b.x + CARD_W } else { p_b.x };

        let obstacles: Vec<layout::Rect> = table_rects
            .iter()
            .filter(|(q, _)| *q != source_key && *q != target_key)
            .map(|(_, r)| *r)
            .collect();

        let route_pts = layout::route(
            layout::Pos { x: ax, y: ay },
            sa,
            layout::Pos { x: bx, y: by },
            sb,
            &obstacles,
            constants::ROUTE_GAP,
        );
        let svg_path = build_rounded_svg_path(&route_pts);
        let segs = layout::relation_segments(p_a.x, ay, p_b.x, by, &obstacles);
        let auto_path = layout::segments_svg_path(&segs);
        let m = &segs[segs.len() / 2];
        let auto_mid = NodeCoordinate {
            x: (m[0].x + 3.0 * m[1].x + 3.0 * m[2].x + m[3].x) / 8.0,
            y: (m[0].y + 3.0 * m[1].y + 3.0 * m[2].y + m[3].y) / 8.0,
        };
        let points = route_pts
            .into_iter()
            .map(|p| NodeCoordinate { x: p.x, y: p.y })
            .collect();

        let (start_label, end_label, cardinality) = match r.kind {
            schema::RefKind::ManyToOne => ("N", "1", "N:1"),
            schema::RefKind::OneToMany => ("1", "N", "1:N"),
            schema::RefKind::OneToOne => ("1", "1", "1:1"),
            schema::RefKind::ManyToMany => ("N", "N", "N:N"),
        };

        edges.push(RoutedEdge {
            from_table: source_key,
            from_col: r.from.column.clone(),
            to_table: target_key,
            to_col: r.to.column.clone(),
            kind: r.kind,
            on_delete: r.on_delete,
            on_update: r.on_update,
            ax,
            ay,
            bx,
            by,
            sa,
            sb,
            points,
            svg_path,
            auto_path,
            auto_mid,
            start_label: start_label.to_string(),
            start_label_pos: NodeCoordinate {
                x: ax + sa * 10.0 - 4.0,
                y: ay - 15.0,
            },
            end_label: end_label.to_string(),
            end_label_pos: NodeCoordinate {
                x: bx + sb * 10.0 - 4.0,
                y: by - 15.0,
            },
            cardinality: cardinality.to_string(),
        });
    }
    edges
}

/// Posiciona as tabelas: as informadas ficam fixas e as demais são afastadas delas.
/// Retorna os retângulos ocupados (base para posicionar os enums).
fn place_tables(
    schema: &Schema,
    pos: &mut HashMap<String, NodeCoordinate>,
    provided_positions: Option<&HashMap<String, NodeCoordinate>>,
) -> Vec<layout::Rect> {
    let mut fixed: Vec<layout::Rect> = Vec::new();
    if let Some(custom) = provided_positions {
        let mut provided: HashSet<String> = HashSet::new();
        for (k, v) in custom {
            if let Some(tbl) = schema.table(k) {
                let qname = tbl.qualified_name();
                fixed.push(layout::Rect {
                    x: v.x,
                    y: v.y,
                    w: CARD_W,
                    h: card_h(tbl.columns.len()),
                });
                pos.insert(qname.clone(), *v);
                provided.insert(qname);
            }
        }
        let (mut names, mut incoming) = (Vec::new(), Vec::new());
        for t in &schema.tables {
            let qname = t.qualified_name();
            if provided.contains(&qname) {
                continue;
            }
            let p = pos
                .get(&qname)
                .copied()
                .unwrap_or(NodeCoordinate { x: 0.0, y: 0.0 });
            incoming.push(layout::Rect {
                x: p.x,
                y: p.y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            });
            names.push(qname);
        }
        let placed = layout::place_without_overlap(&fixed, &incoming, PLACE_GAP);
        for ((qname, p), r) in names.into_iter().zip(placed).zip(&incoming) {
            fixed.push(layout::Rect {
                x: p.x,
                y: p.y,
                ..*r
            });
            pos.insert(qname, NodeCoordinate { x: p.x, y: p.y });
        }
    } else {
        for t in &schema.tables {
            if let Some(p) = pos.get(&t.qualified_name()) {
                fixed.push(layout::Rect {
                    x: p.x,
                    y: p.y,
                    w: CARD_W,
                    h: card_h(t.columns.len()),
                });
            }
        }
    }
    fixed
}

/// Posiciona os enums: os informados ficam fixos; os demais vão para uma grade de 4 colunas
/// abaixo das tabelas, afastados de qualquer cartão já posicionado.
fn place_enums(
    schema: &Schema,
    pos: &mut HashMap<String, NodeCoordinate>,
    fixed: &mut Vec<layout::Rect>,
    provided_positions: Option<&HashMap<String, NodeCoordinate>>,
) -> Vec<EnumVisual> {
    let max_table_bottom = schema
        .tables
        .iter()
        .filter_map(|t| {
            pos.get(&t.qualified_name())
                .map(|p| p.y + card_h(t.columns.len()))
        })
        .fold(0.0_f32, f32::max);
    let enum_base_y = if schema.tables.is_empty() {
        0.0
    } else {
        max_table_bottom + constants::ENUM_BASE_GAP
    };
    // Enums: os com posição informada ficam fixos; os demais vão para uma grade de 4 colunas
    // abaixo das tabelas e são afastados de qualquer cartão que já ocupe o lugar.
    let enum_h = |e: &schema::EnumDef| card_h(e.values.len().max(1));
    let mut enum_pos: Vec<Option<NodeCoordinate>> = Vec::with_capacity(schema.enums.len());
    let (mut pending, mut pending_rects) = (Vec::new(), Vec::new());
    let mut row_y = enum_base_y;
    let mut row_h = 0.0_f32;
    for (idx, e) in schema.enums.iter().enumerate() {
        let key = format!("enum:{}", e.qualified_name());
        if idx > 0 && idx % constants::ENUM_GRID_COLUMNS == 0 {
            row_y += row_h + PLACE_GAP;
            row_h = 0.0;
        }
        row_h = row_h.max(enum_h(e));
        if let Some(c) = provided_positions.and_then(|custom| custom.get(&key).copied()) {
            fixed.push(layout::Rect {
                x: c.x,
                y: c.y,
                w: CARD_W,
                h: enum_h(e),
            });
            enum_pos.push(Some(c));
        } else {
            pending.push(idx);
            pending_rects.push(layout::Rect {
                x: (idx % constants::ENUM_GRID_COLUMNS) as f32 * (CARD_W + constants::ENUM_GAP_X),
                y: row_y,
                w: CARD_W,
                h: enum_h(e),
            });
            enum_pos.push(None);
        }
    }
    let placed = layout::place_without_overlap(fixed, &pending_rects, PLACE_GAP);
    for (idx, p) in pending.into_iter().zip(placed) {
        enum_pos[idx] = Some(NodeCoordinate { x: p.x, y: p.y });
    }
    let mut enums = Vec::with_capacity(schema.enums.len());
    for (e, coord) in schema.enums.iter().zip(enum_pos) {
        let eq = e.qualified_name();
        let key = format!("enum:{eq}");
        let coord = coord.unwrap_or(NodeCoordinate { x: 0.0, y: 0.0 });
        pos.insert(key, coord);
        let referenced_by = schema
            .tables
            .iter()
            .filter(|t| {
                t.columns
                    .iter()
                    .chain(&t.hidden_columns)
                    .any(|c| c.ty == e.name || c.ty == eq)
            })
            .map(schema::Table::qualified_name)
            .collect();
        let values: Vec<String> = e.values.iter().map(|v| v.name.clone()).collect();
        let h = enum_h(e);
        enums.push(EnumVisual {
            name: eq,
            x: coord.x,
            y: coord.y,
            w: CARD_W,
            h,
            values,
            referenced_by,
        });
    }
    enums
}

/// Metadados visuais de cada tabela (posição, cor efetiva, grupo e colunas FK).
fn table_visuals(schema: &Schema, pos: &HashMap<String, NodeCoordinate>) -> Vec<TableVisual> {
    // Colunas que são origem de alguma relação (FK)
    let fks: HashSet<(String, &str)> = schema
        .refs
        .iter()
        .map(|r| (r.from.qualified_table(), r.from.column.as_str()))
        .collect();

    // Metadados visuais de cada tabela
    let mut tables = Vec::with_capacity(schema.tables.len());
    for t in &schema.tables {
        let qname = t.qualified_name();
        let p = pos
            .get(&qname)
            .copied()
            .unwrap_or(NodeCoordinate { x: 0.0, y: 0.0 });
        let grp = schema.group_of(&qname);
        let group = grp.map(|g| g.name.clone());
        let tint = t
            .color
            .clone()
            .or_else(|| grp.and_then(|gr| gr.color.clone()))
            .or_else(|| grp.map(|gr| group_color(schema, &gr.name)));
        let fk_columns = t
            .columns
            .iter()
            .filter(|c| fks.contains(&(qname.clone(), c.name.as_str())))
            .map(|c| c.name.clone())
            .collect();

        tables.push(TableVisual {
            name: qname,
            schema: t.schema.clone(),
            x: p.x,
            y: p.y,
            w: CARD_W,
            h: card_h(t.columns.len()),
            tint,
            group,
            fk_columns,
            hidden_columns: t.hidden_columns.iter().map(|c| c.name.clone()).collect(),
        });
    }
    tables
}

/// Molduras de grupo (caixas que envolvem as tabelas do grupo).
fn group_boxes(schema: &Schema, pos: &HashMap<String, NodeCoordinate>) -> Vec<GroupBox> {
    // Molduras de grupo (caixas que envolvem as tabelas do grupo)
    let mut groups = Vec::new();
    for gr in &schema.groups {
        let members: Vec<_> = gr
            .tables
            .iter()
            .filter_map(|t| {
                let tbl = schema.table(t)?;
                Some((pos.get(&tbl.qualified_name())?, tbl))
            })
            .collect();
        if members.is_empty() {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (p, t) in &members {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x + CARD_W);
            y1 = y1.max(p.y + card_h(t.columns.len()));
        }
        let pad = GROUP_PAD - 8.0;
        let color = gr
            .color
            .clone()
            .unwrap_or_else(|| group_color(schema, &gr.name));
        groups.push(GroupBox {
            name: gr.name.clone(),
            x: x0 - pad,
            y: y0 - pad - 8.0,
            w: x1 - x0 + 2.0 * pad,
            h: y1 - y0 + 2.0 * pad + 8.0,
            color,
            count: members.len(),
            tables: gr.tables.clone(),
        });
    }
    groups
}

/// Calcula toda a geometria da cena (posições, grupos, tabelas, arestas ortogonais roteadas).
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps Option::None callers ergonomic without turbofish"
)]
pub fn compute_scene_internal(
    schema: &Schema,
    provided_positions: Option<&HashMap<String, NodeCoordinate>>,
) -> SceneGeometry {
    let mut pos = auto_layout_schema(schema);
    // Tabelas com posição informada ficam fixas; as demais partem do slot do auto-layout e são
    // afastadas se caírem em cima de um cartão já posicionado (ex.: import em modo append).
    let mut fixed = place_tables(schema, &mut pos, provided_positions);

    ensure_positions(&mut pos, schema);

    let enums = place_enums(schema, &mut pos, &mut fixed, provided_positions);

    let tables = table_visuals(schema, &pos);

    let groups = group_boxes(schema, &pos);

    let edges = route_edges_internal(schema, &pos);
    let lineage_edges = route_lineage_edges_internal(schema, &pos);

    SceneGeometry {
        positions: pos,
        tables,
        enums,
        groups,
        edges,
        lineage_edges,
    }
}

/// Computes orthogonal routed edges for all `Dep` data lineage declarations in `schema` (D10).
#[must_use]
pub fn route_lineage_edges_internal(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
) -> Vec<RoutedLineageEdge> {
    if schema.deps.is_empty() {
        return Vec::new();
    }
    let obstacles: Vec<layout::Rect> = schema
        .tables
        .iter()
        .filter_map(|t| {
            let p = pos.get(&t.qualified_name())?;
            Some(layout::Rect {
                x: p.x,
                y: p.y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            })
        })
        .collect();

    let anchor_y = |t: &schema::Table, p: NodeCoordinate, col: Option<&str>| -> f32 {
        col.and_then(|c| column_anchor_y(t, p, c))
            .unwrap_or(p.y + HEADER_H * 0.5)
    };

    let mut out = Vec::new();
    for dep in &schema.deps {
        for edge in &dep.edges {
            let Some(up_tbl) =
                schema.table_by(edge.upstream.schema.as_deref(), &edge.upstream.table)
            else {
                continue;
            };
            let Some(dn_tbl) =
                schema.table_by(edge.downstream.schema.as_deref(), &edge.downstream.table)
            else {
                continue;
            };
            let up_q = up_tbl.qualified_name();
            let dn_q = dn_tbl.qualified_name();
            let (Some(&up_p), Some(&dn_p)) = (pos.get(&up_q), pos.get(&dn_q)) else {
                continue;
            };
            let up_rect = layout::Rect {
                x: up_p.x,
                y: up_p.y,
                w: CARD_W,
                h: card_h(up_tbl.columns.len()),
            };
            let dn_rect = layout::Rect {
                x: dn_p.x,
                y: dn_p.y,
                w: CARD_W,
                h: card_h(dn_tbl.columns.len()),
            };
            let ay = anchor_y(up_tbl, up_p, edge.upstream.column.as_deref());
            let by = anchor_y(dn_tbl, dn_p, edge.downstream.column.as_deref());
            let (a, _sa, b, sb, pts) = layout::route_lineage_edge(
                up_rect,
                ay,
                dn_rect,
                by,
                &obstacles,
                constants::ROUTE_GAP,
            );
            let points: Vec<NodeCoordinate> = pts
                .iter()
                .map(|pt| NodeCoordinate { x: pt.x, y: pt.y })
                .collect();
            let svg_path = build_rounded_svg_path(&pts);
            out.push(RoutedLineageEdge {
                upstream_table: up_q,
                upstream_column: edge.upstream.column.clone(),
                downstream_table: dn_q,
                downstream_column: edge.downstream.column.clone(),
                color: dep.color.clone(),
                note: dep.note.clone(),
                ax: a.x,
                ay: a.y,
                bx: b.x,
                by: b.y,
                sb,
                points,
                svg_path,
            });
        }
    }
    out
}
