//! Vector SVG export of the positioned diagram, mirroring the canvas rendering.

mod collapse;
mod theme;

use layout::{CARD_W, GROUP_PAD, HEADER_H, ROW_H, TABLE_COLORS, VisibleGraph, card_h};
use schema::{Column, EnumDef, Ref, RefKind, Schema, Table};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use theme::{DOT, FONT, KEY, LAYERS, LINK, LIST, MONO, TABLE, card, esc, hex, icon};

pub use theme::{Selection, Theme};

type GroupBox = (String, String, (f32, f32, f32, f32), usize);

const ENUM_W: f32 = 220.0;
const ENUM_ROW_H: f32 = 26.0;
/// Enum values rendered before collapsing the rest into a `+N a mais` line.
const ENUM_MAX_ROWS: usize = 6;
const PAD: f32 = 48.0;
/// Viewport used when nothing is positioned.
const EMPTY_VIEW: (f32, f32, f32, f32) = (0.0, 0.0, 800.0, 600.0);

fn enum_h(rows: usize) -> f32 {
    HEADER_H
        + (rows.clamp(1, ENUM_MAX_ROWS) + usize::from(rows > ENUM_MAX_ROWS)) as f32 * ENUM_ROW_H
        + 12.0
}

/// Renders the positioned diagram as a standalone SVG.
#[must_use]
pub fn to_svg<S: std::hash::BuildHasher>(
    schema: &Schema,
    positions: &HashMap<String, (f32, f32), S>,
    edges: &crate::EdgeStyles,
    theme: &Theme,
) -> String {
    to_svg_with_selection(schema, positions, edges, theme, &Selection::default())
}

/// Renders the positioned diagram with its active table, enum and relation highlights.
///
/// Position keys are qualified table names or `enum:<qualified name>`. Unpositioned cards
/// are skipped. `edges` preserves relation curves and straight lines from the layout sidecar.
#[must_use]
pub fn to_svg_with_selection<S: std::hash::BuildHasher>(
    schema: &Schema,
    positions: &HashMap<String, (f32, f32), S>,
    edges: &crate::EdgeStyles,
    theme: &Theme,
    selection: &Selection<'_>,
) -> String {
    to_svg_with_collapsed(
        schema,
        positions,
        edges,
        theme,
        selection,
        &HashSet::<String>::new(),
    )
}

/// Like [`to_svg_with_selection`], with the groups in `collapsed` drawn as one block each.
///
/// The tables of a collapsed group are not drawn (their positions are kept), the group frame is
/// replaced by the block, and relations that touch a block become one link per pair of nodes,
/// with a counter when it stands for more than one relation. Unknown group names are ignored.
/// With an empty set the output is identical to [`to_svg_with_selection`].
#[must_use]
pub fn to_svg_with_collapsed<S: std::hash::BuildHasher, C: std::hash::BuildHasher>(
    schema: &Schema,
    positions: &HashMap<String, (f32, f32), S>,
    edges: &crate::EdgeStyles,
    theme: &Theme,
    selection: &Selection<'_>,
    collapsed: &HashSet<String, C>,
) -> String {
    let graph = layout::visible_graph(schema, &collapse::table_rects(schema, positions), collapsed);
    let hidden = schema
        .tables
        .iter()
        .map(Table::qualified_name)
        .filter(|name| matches!(graph.node_of_table(name), layout::NodeId::GroupBlock(_)))
        .collect();
    let scene = Scene {
        schema,
        positions,
        edges,
        theme,
        selection,
        graph,
        hidden,
    };
    let mut bounds = Bounds::new();
    scene.grow_with_cards(&mut bounds);
    let groups = scene.group_boxes(&mut bounds);
    let mut o = String::new();
    scene.render_edges(&mut o, &mut bounds);
    scene.render_grouped_links(&mut o, &mut bounds);
    scene.render_groups(&mut o, &groups);
    scene.render_blocks(&mut o, &mut bounds);
    scene.render_tables(&mut o);
    scene.render_enums(&mut o);
    wrap_document(&o, bounds, theme)
}

/// Growing bounding box of everything drawn, in world coordinates.
#[derive(Clone, Copy)]
struct Bounds {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl Bounds {
    const fn new() -> Self {
        Self {
            min_x: f32::MAX,
            min_y: f32::MAX,
            max_x: f32::MIN,
            max_y: f32::MIN,
        }
    }

    fn grow(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x + w);
        self.max_y = self.max_y.max(y + h);
    }

    const fn is_empty(&self) -> bool {
        self.min_x > self.max_x
    }
}

/// Inputs shared by every render step.
struct Scene<'a, S> {
    schema: &'a Schema,
    positions: &'a HashMap<String, (f32, f32), S>,
    edges: &'a crate::EdgeStyles,
    theme: &'a Theme,
    selection: &'a Selection<'a>,
    /// Nós e ligações visíveis (blocos dos grupos recolhidos no lugar das tabelas).
    graph: VisibleGraph,
    /// Tabelas escondidas por um grupo recolhido.
    hidden: HashSet<String>,
}

impl<S: std::hash::BuildHasher> Scene<'_, S> {
    fn table_pos(&self, t: &Table) -> Option<(f32, f32)> {
        self.positions.get(&t.qualified_name()).copied()
    }

    fn enum_pos(&self, e: &EnumDef) -> Option<(f32, f32)> {
        self.positions
            .get(&format!("enum:{}", e.qualified_name()))
            .copied()
    }

    fn grow_with_cards(&self, bounds: &mut Bounds) {
        for t in &self.schema.tables {
            if self.hidden.contains(&t.qualified_name()) {
                continue;
            }
            if let Some((x, y)) = self.table_pos(t) {
                bounds.grow(x, y, CARD_W, card_h(t.columns.len()));
            }
        }
        for e in &self.schema.enums {
            if let Some((x, y)) = self.enum_pos(e) {
                bounds.grow(x, y, ENUM_W, enum_h(e.values.len()));
            }
        }
    }

    /// Group frames around their positioned members; each frame also grows `bounds`.
    fn group_boxes(&self, bounds: &mut Bounds) -> Vec<GroupBox> {
        let schema = self.schema;
        let mut groups: Vec<GroupBox> = Vec::new();
        for (i, g) in schema.groups.iter().enumerate() {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            let mut n = 0;
            // tabela escondida por um bloco não entra na moldura (grupo recolhido não tem moldura)
            let visible = |t: &&Table| !self.hidden.contains(&t.qualified_name());
            for t in g
                .tables
                .iter()
                .filter_map(|name| schema.table(name))
                .filter(visible)
            {
                if let Some((x, y)) = self.table_pos(t) {
                    n += 1;
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + CARD_W);
                    y1 = y1.max(y + card_h(t.columns.len()));
                }
            }
            if n > 0 {
                let color = g
                    .color
                    .as_deref()
                    .and_then(hex)
                    .unwrap_or_else(|| TABLE_COLORS[i % TABLE_COLORS.len()].to_owned());
                let pad = GROUP_PAD - 8.0;
                let r = (
                    x0 - pad,
                    y0 - pad - 8.0,
                    x1 - x0 + 2.0 * pad,
                    y1 - y0 + 2.0 * pad + 8.0,
                );
                bounds.grow(r.0, r.1, r.2, r.3);
                groups.push((g.name.clone(), color, r, n));
            }
        }
        groups
    }

    /// Relações entre as portas das linhas de coluna.
    fn render_edges(&self, o: &mut String, bounds: &mut Bounds) {
        for r in &self.schema.refs {
            self.render_edge(o, bounds, r);
        }
    }

    fn render_edge(&self, o: &mut String, bounds: &mut Bounds, r: &Ref) {
        let theme = self.theme;
        let (ft, tt) = (r.from.qualified_table(), r.to.qualified_table());
        let (Some(a), Some(b)) = (self.schema.table(&ft), self.schema.table(&tt)) else {
            return;
        };
        // relação com um lado escondido vira ligação agrupada do bloco
        if self.hidden.contains(&a.qualified_name()) || self.hidden.contains(&b.qualified_name()) {
            return;
        }
        let (Some((ax, ay)), Some((bx, by))) = (self.table_pos(a), self.table_pos(b)) else {
            return;
        };
        let row = |table: &Table, col: &str| {
            Some(match table.column_slot(col)? {
                schema::ColumnSlot::Row(i) => HEADER_H + 4.0 + (i as f32 + 0.5) * ROW_H,
                schema::ColumnSlot::Hidden => HEADER_H / 2.0,
            })
        };
        let (Some(from_y), Some(to_y)) = (row(a, &r.from.column), row(b, &r.to.column)) else {
            return;
        };
        let (fy, ty) = (ay + from_y, by + to_y);
        let style = self.edges.get(&crate::edge_key(
            &a.qualified_name(),
            &r.from,
            &b.qualified_name(),
            &r.to,
        ));
        let auto = crate::relation_curve(ax, fy, bx, ty);
        let [start, _, _, end] = auto;
        let segments = if style.is_some() {
            vec![crate::styled_curve(auto, style)]
        } else {
            let obstacles: Vec<layout::Rect> = self
                .schema
                .tables
                .iter()
                .filter(|t| !std::ptr::eq(*t, a) && !std::ptr::eq(*t, b))
                .filter(|t| !self.hidden.contains(&t.qualified_name()))
                .filter_map(|t| {
                    let (x, y) = self.table_pos(t)?;
                    Some(layout::Rect {
                        x,
                        y,
                        w: CARD_W,
                        h: card_h(t.columns.len()),
                    })
                })
                .chain(self.block_rects())
                .collect();
            crate::relation_segments(ax, fy, bx, ty, &obstacles)
        };
        for point in segments.iter().flatten() {
            bounds.grow(point.x, point.y, 0.0, 0.0);
        }
        let path = crate::segments_svg_path(&segments);
        let (sx, ex) = (start.x, end.x);
        let (fy, ty) = (start.y, end.y);
        let (from_label, to_label) = match r.kind {
            RefKind::ManyToOne => ("N", "1"),
            RefKind::OneToMany => ("1", "N"),
            RefKind::OneToOne => ("1", "1"),
            RefKind::ManyToMany => ("N", "N"),
        };
        let lx = sx + (auto[1].x - sx).signum() * 11.0;
        let rx = ex + (auto[2].x - ex).signum() * 11.0;
        let selection = self.selection;
        let active = selection.tables.contains(&ft)
            || selection.tables.contains(&tt)
            || selection.relation
                == Some((
                    (ft.as_str(), r.from.column.as_str()),
                    (tt.as_str(), r.to.column.as_str()),
                ));
        let (stroke, width, label) = if active {
            let _ = writeln!(
                o,
                "  <path d=\"{path}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"0.16\" stroke-width=\"8\"/>",
                theme.accent
            );
            (&theme.accent, 1.8, &theme.accent)
        } else {
            (&theme.relation, 1.4, &theme.text_faint)
        };
        let _ = writeln!(
            o,
            "  <path d=\"{path}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{width}\"/><circle cx=\"{sx}\" cy=\"{fy}\" r=\"3\" fill=\"{stroke}\"/><circle cx=\"{ex}\" cy=\"{ty}\" r=\"3.5\" fill=\"{}\" stroke=\"{stroke}\" stroke-width=\"1.5\"/><text x=\"{lx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{MONO}\" font-size=\"10\" font-weight=\"500\" fill=\"{label}\">{from_label}</text><text x=\"{rx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{MONO}\" font-size=\"10\" font-weight=\"500\" fill=\"{label}\">{to_label}</text>",
            theme.card,
            fy - 6.0,
            ty - 6.0,
        );
    }

    fn render_groups(&self, o: &mut String, groups: &[GroupBox]) {
        let (fill, border) = if self.theme.dark {
            (0.06, 0.18)
        } else {
            (0.07, 0.22)
        };
        for (name, color, (x, y, gw, gh), n) in groups {
            let name_x = x + 35.0;
            let pill_w = 12.0 + n.to_string().len() as f32 * 6.3;
            let pill_x = name_x + name.chars().count() as f32 * 6.5 + 6.0;
            let _ = writeln!(
                o,
                "  <rect x=\"{x}\" y=\"{y}\" width=\"{gw}\" height=\"{gh}\" rx=\"20\" fill=\"{color}\" fill-opacity=\"{fill}\" stroke=\"{color}\" stroke-opacity=\"{border}\"/>"
            );
            icon(o, LAYERS, color, x + 16.0, y + 15.5, 13.0);
            let _ = writeln!(
                o,
                "  <text x=\"{name_x}\" y=\"{}\" font-size=\"12\" font-weight=\"600\" fill=\"{color}\">{}</text><rect x=\"{pill_x}\" y=\"{}\" width=\"{pill_w}\" height=\"16\" rx=\"8\" fill=\"{color}\" fill-opacity=\"0.14\"/><text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"{MONO}\" font-size=\"10.5\" font-weight=\"500\" fill=\"{color}\">{n}</text>",
                y + 26.0,
                esc(name),
                y + 14.0,
                pill_x + pill_w / 2.0,
                y + 26.0
            );
        }
    }

    fn render_tables(&self, o: &mut String) {
        let fks: HashSet<_> = self
            .schema
            .refs
            .iter()
            .map(|r| (r.from.qualified_table(), r.from.column.as_str()))
            .collect();
        // Selected tables are drawn last, on top.
        let mut tables: Vec<_> = self.schema.tables.iter().collect();
        tables.sort_by_key(|t| self.selection.tables.contains(&t.qualified_name()));
        for t in tables {
            let Some(pos) = self.table_pos(t) else {
                continue;
            };
            if self.hidden.contains(&t.qualified_name()) {
                continue;
            }
            self.render_table(o, t, pos, &fks);
        }
    }

    /// Group colour of the table, used to tint its header glyph.
    fn table_tint(&self, t: &Table, name: &str) -> Option<String> {
        let schema = self.schema;
        t.color.as_deref().and_then(hex).or_else(|| {
            let group = schema.group_of(name)?;
            let index = schema.groups.iter().position(|g| g.name == group.name)?;
            Some(
                group
                    .color
                    .as_deref()
                    .and_then(hex)
                    .unwrap_or_else(|| TABLE_COLORS[index % TABLE_COLORS.len()].to_owned()),
            )
        })
    }

    fn render_table(
        &self,
        o: &mut String,
        t: &Table,
        pos: (f32, f32),
        fks: &HashSet<(String, &str)>,
    ) {
        let theme = self.theme;
        let name = t.qualified_name();
        let tint = self.table_tint(t, &name);
        let h = card_h(t.columns.len());
        let active = self.selection.tables.contains(&name);
        card(o, theme, pos, CARD_W, h, active, false);
        icon(
            o,
            TABLE,
            tint.as_deref().unwrap_or(&theme.accent),
            12.0,
            15.0,
            14.0,
        );
        let _ = writeln!(
            o,
            "    <text x=\"35\" y=\"26\" font-size=\"13\" font-weight=\"600\" fill=\"{}\">{}</text>\n    <text x=\"{}\" y=\"26\" text-anchor=\"end\" font-family=\"{MONO}\" font-size=\"10.5\" font-weight=\"500\" fill=\"{}\">{}</text>",
            theme.text,
            esc(&t.name),
            CARD_W - 16.0,
            theme.text_faint,
            t.columns.len() + t.hidden_columns.len()
        );
        if let Some(schema) = &t.schema {
            let w = 10.0 + schema.chars().count() as f32 * 5.8;
            let x = CARD_W - 43.0 - w;
            let _ = writeln!(
                o,
                "    <rect x=\"{x}\" y=\"15\" width=\"{w}\" height=\"14\" rx=\"4\" fill=\"{}\" fill-opacity=\"0.16\"/><text x=\"{}\" y=\"25.5\" font-size=\"10\" fill=\"{}\">{}</text>",
                theme.accent,
                x + 5.0,
                theme.text_muted,
                esc(schema)
            );
        }
        for (i, c) in t.columns.iter().enumerate() {
            let is_fk = c.fk || fks.contains(&(name.clone(), c.name.as_str()));
            self.render_column(o, t, c, i, is_fk);
        }
        o.push_str("  </g>\n");
    }

    fn render_column(&self, o: &mut String, t: &Table, c: &Column, i: usize, is_fk: bool) {
        let theme = self.theme;
        let middle = HEADER_H + 4.0 + (i as f32 + 0.5) * ROW_H;
        let baseline = middle + 4.0;
        let (shape, color) = if c.pk {
            (KEY, &theme.accent)
        } else if is_fk {
            (LINK, &theme.link)
        } else {
            (DOT, &theme.text_faint)
        };
        icon(o, shape, color, 13.0, middle - 6.0, 12.0);
        let right = CARD_W - 12.0;
        let _ = writeln!(
            o,
            "    <text x=\"{right}\" y=\"{baseline}\" text-anchor=\"end\" font-family=\"{MONO}\" font-size=\"11\" fill=\"{}\">{}</text>",
            theme.text_faint,
            esc(&c.ty)
        );
        let mut badge_right = right - c.ty.chars().count() as f32 * 6.6 - 8.0;
        let has_idx = t
            .indexes
            .iter()
            .any(|ix| !ix.pk && ix.references_column(&c.name));
        for (show, label, ink) in [
            (c.check.is_some(), "CHK", theme.text_faint.as_str()),
            (c.default_value.is_some(), "DEF", theme.text_faint.as_str()),
            (c.unique, "UQ", theme.text_faint.as_str()),
            (c.not_null, "NN", theme.text_faint.as_str()),
            (has_idx, "IDX", TABLE_COLORS[1]),
        ] {
            if show {
                let _ = writeln!(
                    o,
                    "    <text x=\"{badge_right}\" y=\"{baseline}\" text-anchor=\"end\" font-family=\"{MONO}\" font-size=\"9\" font-weight=\"600\" fill=\"{ink}\">{label}</text>"
                );
                badge_right -= label.len() as f32 * 5.4 + 8.0;
            }
        }
        let name_w = (badge_right - 34.0).max(1.0);
        let weight = if c.pk { 500 } else { 400 };
        let _ = writeln!(
            o,
            "    <svg x=\"34\" y=\"{}\" width=\"{name_w}\" height=\"{ROW_H}\" overflow=\"hidden\"><text y=\"19\" font-size=\"12.5\" font-weight=\"{weight}\" fill=\"{}\">{}</text></svg>",
            middle - ROW_H / 2.0,
            theme.text,
            esc(&c.name)
        );
    }

    fn render_enums(&self, o: &mut String) {
        for e in &self.schema.enums {
            let Some(pos) = self.enum_pos(e) else {
                continue;
            };
            self.render_enum(o, e, pos);
        }
    }

    fn render_enum(&self, o: &mut String, e: &EnumDef, pos: (f32, f32)) {
        let theme = self.theme;
        let qualified = e.qualified_name();
        let h = enum_h(e.values.len());
        let active = self
            .selection
            .enum_name
            .is_some_and(|name| name == e.name || name == qualified);
        card(o, theme, pos, ENUM_W, h, active, true);
        icon(o, LIST, &theme.accent, 12.0, 15.0, 14.0);
        let _ = writeln!(
            o,
            "    <text x=\"35\" y=\"26\" font-size=\"13\" font-weight=\"600\" fill=\"{}\">{}</text><text x=\"{}\" y=\"25.5\" text-anchor=\"end\" font-family=\"{MONO}\" font-size=\"9\" font-weight=\"600\" fill=\"{}\">ENUM</text>",
            theme.text,
            esc(&e.name),
            ENUM_W - 12.0,
            theme.text_faint
        );
        for (i, v) in e.values.iter().take(ENUM_MAX_ROWS).enumerate() {
            let middle = HEADER_H + 6.0 + (i as f32 + 0.5) * ENUM_ROW_H;
            icon(o, DOT, &theme.accent, 14.0, middle - 7.0, 14.0);
            let _ = writeln!(
                o,
                "    <text x=\"37\" y=\"{}\" font-family=\"{MONO}\" font-size=\"12.5\" fill=\"{}\">{}</text>",
                middle + 4.0,
                theme.text_muted,
                esc(&v.name)
            );
        }
        let omitted = if e.values.is_empty() {
            Some("(sem valores)".to_owned())
        } else if e.values.len() > ENUM_MAX_ROWS {
            Some(format!("+{} a mais", e.values.len() - ENUM_MAX_ROWS))
        } else {
            None
        };
        if let Some(label) = omitted {
            let y = HEADER_H
                + 6.0
                + (e.values.len().min(ENUM_MAX_ROWS) as f32 + 0.5) * ENUM_ROW_H
                + 4.0;
            let _ = writeln!(
                o,
                "    <text x=\"14\" y=\"{y}\" font-family=\"{MONO}\" font-size=\"12.5\" fill=\"{}\">{label}</text>",
                theme.text_faint
            );
        }
        o.push_str("  </g>\n");
    }
}

/// Wraps the rendered body into the `<svg>` root with grid, shadow filter and viewBox.
fn wrap_document(body: &str, mut bb: Bounds, theme: &Theme) -> String {
    if bb.is_empty() {
        bb = Bounds {
            min_x: EMPTY_VIEW.0,
            min_y: EMPTY_VIEW.1,
            max_x: EMPTY_VIEW.2,
            max_y: EMPTY_VIEW.3,
        };
    }
    let (vx, vy) = ((bb.min_x - PAD).floor(), (bb.min_y - PAD).floor());
    let (w, h) = ((bb.max_x + PAD - vx).ceil(), (bb.max_y + PAD - vy).ceil());
    let shadow = if theme.dark { 0.25 } else { 0.06 };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{vx} {vy} {w} {h}\" width=\"{w}\" height=\"{h}\" font-family=\"{FONT}\">\n  <defs><pattern id=\"canvas-grid\" x=\"-0.75\" y=\"-0.75\" width=\"24\" height=\"24\" patternUnits=\"userSpaceOnUse\"><rect width=\"1.5\" height=\"1.5\" fill=\"{}\"/></pattern><filter id=\"card-shadow\" x=\"-20%\" y=\"-30%\" width=\"140%\" height=\"160%\"><feDropShadow dy=\"2\" stdDeviation=\"4\" flood-opacity=\"{shadow}\"/></filter></defs>\n  <rect x=\"{vx}\" y=\"{vy}\" width=\"{w}\" height=\"{h}\" fill=\"{}\"/>\n  <rect x=\"{vx}\" y=\"{vy}\" width=\"{w}\" height=\"{h}\" fill=\"url(#canvas-grid)\"/>\n{body}</svg>\n",
        theme.grid, theme.background
    )
}

#[cfg(test)]
mod tests;
