//! Geometria da cena: auto-layout, roteamento ortogonal de arestas e caixas de grupos.

use crate::constants;
use crate::types::{
    EnumVisual, GroupBlock, GroupBox, GroupedLink, GroupedLinkKind, LayoutMetrics, NodeCoordinate,
    NodeKind, NodeRef, RoutedEdge, RoutedLineageEdge, SceneGeometry, TableVisual,
};
use layout::{
    CARD_W, CollapsedClusters, GROUP_PAD, HEADER_H, LinkKind, NodeId, ROW_H, RefId, TABLE_COLORS,
    VisibleGraph, VisibleNode, card_h,
};
use schema::{ColumnSlot, Schema};
use std::borrow::Cow;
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
    let resolved = positions_with_fallback(&schema, positions, &HashSet::<String>::new());
    route_edges_internal(&schema, &resolved)
}

/// Posições que o roteamento usa: as informadas quando cobrem todas as tabelas; senão, o mesmo
/// caminho da cena (`resolve_table_positions`), em que as informadas guiam o auto-layout das
/// ausentes. Fonte única do fallback de `route_edges_for_source` e de `AnalyzedDocument`.
pub(crate) fn positions_with_fallback<'a, S: std::hash::BuildHasher>(
    schema: &Schema,
    positions: &'a HashMap<String, NodeCoordinate>,
    collapsed: &HashSet<String, S>,
) -> Cow<'a, HashMap<String, NodeCoordinate>> {
    let complete = schema
        .tables
        .iter()
        .all(|t| positions.contains_key(&t.qualified_name()));
    if complete {
        return Cow::Borrowed(positions);
    }
    Cow::Owned(resolve_table_positions(schema, Some(positions), collapsed).0)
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
    auto_layout_schema_collapsed(schema, &HashSet::new(), None)
}

/// Auto-layout em que cada grupo de `collapsed` entra como um nó do tamanho do bloco
/// (`layout::compute_diagram_positions_collapsed`, D7). `current` traz as posições atuais: delas
/// sai o arranjo interno das tabelas escondidas e a âncora do bloco; tabela sem posição atual
/// usa o slot do auto-layout expandido. Sem grupos recolhidos o resultado é o de
/// [`auto_layout_schema`].
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn auto_layout_schema_collapsed<S: std::hash::BuildHasher>(
    schema: &Schema,
    collapsed: &HashSet<String, S>,
    current: Option<&HashMap<String, NodeCoordinate>>,
) -> HashMap<String, NodeCoordinate> {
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
    // o último cluster (tabelas sem grupo) nunca é recolhido
    let flags: Vec<bool> = schema
        .groups
        .iter()
        .map(|g| collapsed.contains(&g.name))
        .chain(std::iter::once(false))
        .collect();
    let pos = match clusters.as_deref() {
        Some(clusters) if flags.iter().any(|&f| f) => {
            let slots = layout::compute_diagram_positions(&col_counts, &edges, Some(clusters));
            let seed: Vec<layout::Pos> = schema
                .tables
                .iter()
                .zip(&slots)
                .map(|(t, slot)| {
                    current
                        .and_then(|c| c.get(&t.qualified_name()))
                        .map_or(*slot, |p| layout::Pos { x: p.x, y: p.y })
                })
                .collect();
            layout::compute_diagram_positions_collapsed(
                &col_counts,
                &edges,
                clusters,
                &CollapsedClusters {
                    collapsed: &flags,
                    current: &seed,
                },
            )
        }
        clusters => layout::compute_diagram_positions(&col_counts, &edges, clusters),
    };
    schema
        .tables
        .iter()
        .zip(pos)
        .map(|(t, p)| (t.qualified_name(), NodeCoordinate { x: p.x, y: p.y }))
        .collect()
}

/// Desloca todas as tabelas de `group` por `(dx, dy)` (arrasto do bloco, D4); as demais não se movem.
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn translate_group_positions(
    schema: &Schema,
    positions: &HashMap<String, NodeCoordinate>,
    group: &str,
    dx: f32,
    dy: f32,
) -> HashMap<String, NodeCoordinate> {
    let mut moved: HashMap<String, layout::Pos> = positions
        .iter()
        .map(|(k, p)| (k.clone(), layout::Pos { x: p.x, y: p.y }))
        .collect();
    layout::translate_group(schema, &mut moved, group, dx, dy);
    moved
        .into_iter()
        .map(|(k, p)| (k, NodeCoordinate { x: p.x, y: p.y }))
        .collect()
}

/// Como [`translate_group_positions`] para o arrasto de um bloco recolhido: pula tabelas que
/// pertencem ao bloco de outro grupo recolhido (`layout::translate_collapsed_group`).
#[must_use]
pub(crate) fn translate_collapsed_group_positions<S: std::hash::BuildHasher>(
    schema: &Schema,
    positions: &HashMap<String, NodeCoordinate>,
    group: &str,
    dx: f32,
    dy: f32,
    collapsed: &HashSet<String, S>,
) -> HashMap<String, NodeCoordinate> {
    let mut moved: HashMap<String, layout::Pos> = positions
        .iter()
        .map(|(k, p)| (k.clone(), layout::Pos { x: p.x, y: p.y }))
        .collect();
    layout::translate_collapsed_group(schema, &mut moved, group, dx, dy, collapsed);
    moved
        .into_iter()
        .map(|(k, p)| (k, NodeCoordinate { x: p.x, y: p.y }))
        .collect()
}

/// Retângulo de cada tabela em `pos` (origem se faltar posição), na ordem de `schema.tables`.
fn table_rects(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
) -> Vec<(String, layout::Rect)> {
    let origin = NodeCoordinate { x: 0.0, y: 0.0 };
    schema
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
        .collect()
}

/// Nós e ligações visíveis; `None` sem grupos recolhidos (nada some e nada se agrupa).
fn visible_of<S: std::hash::BuildHasher>(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
    collapsed: &HashSet<String, S>,
) -> Option<VisibleGraph> {
    if collapsed.is_empty() {
        return None;
    }
    let rects: HashMap<String, layout::Rect> = table_rects(schema, pos).into_iter().collect();
    Some(layout::visible_graph(schema, &rects, collapsed))
}

/// Grupo recolhido cujo bloco esconde a tabela `qualified`, se houver.
fn hidden_in(graph: Option<&VisibleGraph>, qualified: &str) -> Option<String> {
    match graph?.node_of_table(qualified) {
        NodeId::GroupBlock(group) => Some(group),
        NodeId::Table(_) => None,
    }
}

/// Retângulos dos blocos: obstáculos das rotas entre os nós visíveis.
fn block_rects(graph: Option<&VisibleGraph>) -> Vec<layout::Rect> {
    graph.map_or_else(Vec::new, |g| {
        g.nodes
            .iter()
            .filter(|n| matches!(n, VisibleNode::GroupBlock { .. }))
            .map(VisibleNode::rect)
            .collect()
    })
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
    route_edges_collapsed(schema, pos, &HashSet::new())
}

/// Como [`route_edges_internal`], com os grupos de `collapsed` recolhidos: só as relações entre
/// tabelas visíveis são roteadas (as que tocam um bloco saem em [`route_grouped_links_internal`])
/// e os blocos entram como obstáculos.
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn route_edges_collapsed<S: std::hash::BuildHasher>(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
    collapsed: &HashSet<String, S>,
) -> Vec<RoutedEdge> {
    let origin = NodeCoordinate { x: 0.0, y: 0.0 };
    let graph = visible_of(schema, pos, collapsed);
    // retângulos calculados uma única vez; cada aresta filtra os seus dois extremos
    let visible_rects: Vec<(String, layout::Rect)> = table_rects(schema, pos)
        .into_iter()
        .filter(|(q, _)| hidden_in(graph.as_ref(), q).is_none())
        .collect();
    let blocks = block_rects(graph.as_ref());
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
        if hidden_in(graph.as_ref(), &source_key).is_some()
            || hidden_in(graph.as_ref(), &target_key).is_some()
        {
            continue;
        }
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

        let obstacles: Vec<layout::Rect> = visible_rects
            .iter()
            .filter(|(q, _)| *q != source_key && *q != target_key)
            .map(|(_, r)| *r)
            .chain(blocks.iter().copied())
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

/// Metadados visuais de cada tabela (posição, cor efetiva, grupo, colunas FK e bloco que a esconde).
fn table_visuals(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
    graph: Option<&VisibleGraph>,
) -> Vec<TableVisual> {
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

        let collapsed_in = hidden_in(graph, &qname);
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
            collapsed_in,
        });
    }
    tables
}

/// Molduras de grupo (caixas que envolvem as tabelas do grupo). O grupo recolhido não tem
/// moldura (o bloco a substitui) e tabela escondida por um bloco não entra na moldura de outro.
fn group_boxes(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
    graph: Option<&VisibleGraph>,
) -> Vec<GroupBox> {
    // Molduras de grupo (caixas que envolvem as tabelas do grupo)
    let mut groups = Vec::new();
    for gr in &schema.groups {
        let members: Vec<_> = gr
            .tables
            .iter()
            .filter_map(|t| {
                let tbl = schema.table(t)?;
                let qualified = tbl.qualified_name();
                if hidden_in(graph, &qualified).is_some() {
                    return None;
                }
                Some((pos.get(&qualified)?, tbl))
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

/// Blocos dos grupos recolhidos (no lugar das tabelas escondidas).
fn group_blocks(schema: &Schema, graph: Option<&VisibleGraph>) -> Vec<GroupBlock> {
    let Some(graph) = graph else {
        return Vec::new();
    };
    graph
        .nodes
        .iter()
        .filter_map(|node| match node {
            VisibleNode::GroupBlock {
                group,
                rect,
                color,
                table_count,
            } => Some(GroupBlock {
                group: group.clone(),
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                color: color.clone().unwrap_or_else(|| group_color(schema, group)),
                count: *table_count,
                tables: schema
                    .tables
                    .iter()
                    .map(schema::Table::qualified_name)
                    .filter(|q| hidden_in(Some(graph), q).as_deref() == Some(group.as_str()))
                    .collect(),
            }),
            VisibleNode::Table { .. } => None,
        })
        .collect()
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
    compute_scene_collapsed(schema, provided_positions, &HashSet::new())
}

/// Posição final de todas as tabelas (e os retângulos já ocupados, base dos enums): o caminho
/// único da cena e das rotas, para o bloco de um grupo recolhido ser o mesmo nos dois.
///
/// Tabelas com posição informada ficam fixas; as demais partem do slot do auto-layout (que usa as
/// informadas como arranjo atual) e são afastadas se caírem em cima de um cartão já posicionado
/// (ex.: import em modo append). Tabela sem posição alguma cai na origem.
pub(crate) fn resolve_table_positions<S: std::hash::BuildHasher>(
    schema: &Schema,
    provided_positions: Option<&HashMap<String, NodeCoordinate>>,
    collapsed: &HashSet<String, S>,
) -> (HashMap<String, NodeCoordinate>, Vec<layout::Rect>) {
    let mut pos = auto_layout_schema_collapsed(schema, collapsed, provided_positions);
    let fixed = place_tables(schema, &mut pos, provided_positions);
    ensure_positions(&mut pos, schema);
    (pos, fixed)
}

/// Como [`compute_scene_internal`], com os grupos de `collapsed` recolhidos (#196): o auto-layout
/// trata o grupo como um nó, `groups` deixa de trazer a moldura dele, `blocks` traz o bloco,
/// `edges` e `lineage_edges` só ligam nós visíveis e `grouped_links` traz o resto. As tabelas
/// escondidas continuam em `positions` e em `tables` (com `collapsed_in`). Nome de grupo
/// inexistente é ignorado; conjunto vazio devolve a cena de sempre.
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn compute_scene_collapsed<S: std::hash::BuildHasher>(
    schema: &Schema,
    provided_positions: Option<&HashMap<String, NodeCoordinate>>,
    collapsed: &HashSet<String, S>,
) -> SceneGeometry {
    let (mut pos, mut fixed) = resolve_table_positions(schema, provided_positions, collapsed);

    let enums = place_enums(schema, &mut pos, &mut fixed, provided_positions);

    let graph = visible_of(schema, &pos, collapsed);
    let tables = table_visuals(schema, &pos, graph.as_ref());

    let groups = group_boxes(schema, &pos, graph.as_ref());
    let blocks = group_blocks(schema, graph.as_ref());

    let edges = route_edges_collapsed(schema, &pos, collapsed);
    let lineage_edges = route_lineage_edges_collapsed(schema, &pos, collapsed);
    let grouped_links = route_grouped_links_internal(schema, &pos, collapsed);

    SceneGeometry {
        positions: pos,
        tables,
        enums,
        groups,
        edges,
        lineage_edges,
        blocks,
        grouped_links,
    }
}

/// Ponto a meia distância do comprimento de uma polilinha (onde fica o contador da ligação).
fn polyline_midpoint(pts: &[layout::Pos]) -> NodeCoordinate {
    let length = |a: layout::Pos, b: layout::Pos| (b.x - a.x).hypot(b.y - a.y);
    let total: f32 = pts.windows(2).map(|w| length(w[0], w[1])).sum();
    let mut left = total / 2.0;
    for w in pts.windows(2) {
        let len = length(w[0], w[1]);
        if left <= len && len > 0.0 {
            let k = left / len;
            return NodeCoordinate {
                x: w[0].x + (w[1].x - w[0].x) * k,
                y: w[0].y + (w[1].y - w[0].y) * k,
            };
        }
        left -= len;
    }
    pts.first()
        .map_or(NodeCoordinate { x: 0.0, y: 0.0 }, |p| NodeCoordinate {
            x: p.x,
            y: p.y,
        })
}

/// Ligações que tocam um bloco: as relações (e a linhagem) para o mesmo par de nós visíveis viram
/// uma só, com o contador em `count`, roteada entre as bordas dos nós e desviando dos demais.
/// Sem grupos recolhidos devolve lista vazia. O lado da tabela ancora no cabeçalho; o do bloco, no
/// meio.
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn route_grouped_links_internal<S: std::hash::BuildHasher>(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
    collapsed: &HashSet<String, S>,
) -> Vec<GroupedLink> {
    let Some(graph) = visible_of(schema, pos, collapsed) else {
        return Vec::new();
    };
    let rects: HashMap<NodeId, layout::Rect> =
        graph.nodes.iter().map(|n| (n.id(), n.rect())).collect();
    let touches_block = |id: &NodeId| matches!(id, NodeId::GroupBlock(_));
    let node_ref = |id: &NodeId| match id {
        NodeId::Table(name) => NodeRef {
            kind: NodeKind::Table,
            name: name.clone(),
        },
        NodeId::GroupBlock(name) => NodeRef {
            kind: NodeKind::GroupBlock,
            name: name.clone(),
        },
    };
    let mut out = Vec::new();
    for link in graph
        .links
        .iter()
        .filter(|l| touches_block(&l.from) || touches_block(&l.to))
    {
        let (Some(&from), Some(&to)) = (rects.get(&link.from), rects.get(&link.to)) else {
            continue;
        };
        let anchor_y = |id: &NodeId, rect: layout::Rect| {
            if touches_block(id) {
                rect.y + rect.h * 0.5
            } else {
                rect.y + HEADER_H * 0.5
            }
        };
        let (ay, by) = (anchor_y(&link.from, from), anchor_y(&link.to, to));
        let (sa, sb) = if from.x + from.w < to.x {
            (1.0, -1.0)
        } else if to.x + to.w < from.x {
            (-1.0, 1.0)
        } else {
            (1.0, 1.0)
        };
        let ax = if sa > 0.0 { from.x + from.w } else { from.x };
        let bx = if sb > 0.0 { to.x + to.w } else { to.x };
        let obstacles: Vec<layout::Rect> = rects
            .iter()
            .filter(|(id, _)| **id != link.from && **id != link.to)
            .map(|(_, r)| *r)
            .collect();
        let pts = layout::route(
            layout::Pos { x: ax, y: ay },
            sa,
            layout::Pos { x: bx, y: by },
            sb,
            &obstacles,
            constants::ROUTE_GAP,
        );
        let color = match link.refs.first() {
            Some(RefId::Lineage { dep, .. }) => schema.deps.get(*dep).and_then(|d| d.color.clone()),
            _ => None,
        };
        out.push(GroupedLink {
            kind: match link.kind {
                LinkKind::Relation => GroupedLinkKind::Relation,
                LinkKind::Lineage => GroupedLinkKind::Lineage,
            },
            from: node_ref(&link.from),
            to: node_ref(&link.to),
            count: link.count(),
            ax,
            ay,
            bx,
            by,
            sa,
            sb,
            svg_path: build_rounded_svg_path(&pts),
            label_pos: polyline_midpoint(&pts),
            points: pts
                .iter()
                .map(|p| NodeCoordinate { x: p.x, y: p.y })
                .collect(),
            color,
        });
    }
    out
}

/// Computes orthogonal routed edges for all `Dep` data lineage declarations in `schema` (D10).
/// Com os grupos de `collapsed` recolhidos, só a linhagem entre tabelas visíveis é roteada e os
/// blocos entram como obstáculos.
#[must_use]
#[expect(
    clippy::implicit_hasher,
    reason = "Concrete HashMap<String, NodeCoordinate> keeps callers ergonomic without turbofish"
)]
pub fn route_lineage_edges_collapsed<S: std::hash::BuildHasher>(
    schema: &Schema,
    pos: &HashMap<String, NodeCoordinate>,
    collapsed: &HashSet<String, S>,
) -> Vec<RoutedLineageEdge> {
    if schema.deps.is_empty() {
        return Vec::new();
    }
    let graph = visible_of(schema, pos, collapsed);
    let obstacles: Vec<layout::Rect> = schema
        .tables
        .iter()
        .filter(|t| hidden_in(graph.as_ref(), &t.qualified_name()).is_none())
        .filter_map(|t| {
            let p = pos.get(&t.qualified_name())?;
            Some(layout::Rect {
                x: p.x,
                y: p.y,
                w: CARD_W,
                h: card_h(t.columns.len()),
            })
        })
        .chain(block_rects(graph.as_ref()))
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
            if hidden_in(graph.as_ref(), &up_q).is_some()
                || hidden_in(graph.as_ref(), &dn_q).is_some()
            {
                continue;
            }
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
