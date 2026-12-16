//! Montagem do quadro: `Diagram::view`, camada vetorial (grade, arestas, alça, ligação provisória) e molduras de grupo.

use crate::constants::{
    CARD_ROWS_TOP_PAD, DIFF_DASH_GAP_PX, DIFF_DASH_PX, DIFF_EDGE_W_PX, DIFF_GHOST_OPACITY,
    DIFF_UNCHANGED_OPACITY, LINEAGE_ARROW_PX, LINEAGE_DASH_GAP_PX, LINEAGE_DASH_PX,
    LINEAGE_EDGE_W_PX, LINEAGE_ROUTE_GAP_PX,
};
use crate::diff_view::{DiffStatus, DiffView};
use crate::glass::{FONT_MONO, Glass, TABLE_COLORS, hex};
use crate::motion;
use gpui_kit::*;
use std::rc::Rc;
use std::time::Instant;

use layout::{CARD_W, HEADER_H, ROW_H};

use super::basic_edit::slot_offset_y;
use super::diff_mode::diff_color;
use super::{Diagram, Drag};

/// Peso de opacidade do que fica fora da vizinhança no Modo Foco.
pub(super) const FOCUS_DIM: f32 = 0.18;

/// Aresta pronta para desenhar (coordenadas locais ao canvas).
pub(super) struct Edge {
    pub(super) a: Point<Pixels>,
    pub(super) b: Point<Pixels>,
    pub(super) sa: f32,
    pub(super) sb: f32,
    pub(super) pts: Vec<[Point<Pixels>; 4]>,
    pub(super) lit: f32,
    pub(super) dim: f32,
    /// cardinalidade nas pontas; vazia na ligação agrupada de um bloco
    pub(super) ends: (&'static str, &'static str),
    /// cor do status no modo Comparar (adicionada/modificada)
    pub(super) tint: Option<Hsla>,
}

/// Cardinalidade desenhada nas pontas (origem, destino) de uma relação.
pub(super) const fn ref_ends(kind: schema::RefKind) -> (&'static str, &'static str) {
    match kind {
        schema::RefKind::ManyToOne => ("N", "1"),
        schema::RefKind::OneToMany => ("1", "N"),
        schema::RefKind::OneToOne => ("1", "1"),
        schema::RefKind::ManyToMany => ("N", "N"),
    }
}

/// Estado do quadro compartilhado entre as partes de [`Diagram::view`].
pub(super) struct Frame {
    pub(super) now: Instant,
    pub(super) z: f32,
    pub(super) pan_x: f32,
    pub(super) pan_y: f32,
    pub(super) in_diff: bool,
    pub(super) dv: Option<Rc<DiffView>>,
    pub(super) focus_sub: Option<schema::FocusSubgraph>,
}

impl Frame {
    /// Esmaecimento do que não mudou no modo Comparar.
    pub(super) fn diff_dim(&self, status: Option<DiffStatus>) -> f32 {
        if self.in_diff && status.is_none() {
            DIFF_UNCHANGED_OPACITY
        } else {
            1.0
        }
    }
}

/// Aresta de linhagem (`Dep`) pronta para desenhar (polilinha em coordenadas locais + cor + lado de entrada).
pub(super) struct LineageEdgeDraw {
    pub(super) pts: Vec<Point<Pixels>>,
    pub(super) sb: f32,
    pub(super) color: Hsla,
}

/// O que a pintura da camada vetorial consome.
pub(super) struct VectorScene {
    drag_cursor: Option<CursorStyle>,
    edges: Vec<Edge>,
    lineage_edges: Vec<LineageEdgeDraw>,
    removed_edges: Vec<(Point<Pixels>, Point<Pixels>)>,
    handle: Option<Point<Pixels>>,
    pending: Option<(Point<Pixels>, Point<Pixels>, bool)>,
    snap_guides: Vec<(Point<Pixels>, Point<Pixels>)>,
}

impl Diagram {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI canvas builder; splitting obscures the layer hierarchy."
    )]
    pub fn view(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        if self.advance_motion(now, motion::disabled() || cx.reduce_motion()) {
            window.request_animation_frame();
        }
        if self.needs_fit {
            self.do_fit();
        }
        let z = self.zoom;
        let (pan_x, pan_y) = self.pan;
        // cursor da ação em curso: vale na janela toda (o cartão sob o ponteiro não o troca)
        let drag_cursor = match &self.drag {
            Some(
                Drag::Pan { .. }
                | Drag::Cards { .. }
                | Drag::Group { .. }
                | Drag::Enum { .. }
                | Drag::Edge { .. }
                | Drag::Minimap { .. },
            ) => Some(CursorStyle::ClosedHand),
            Some(Drag::Marquee { .. } | Drag::Link { .. }) => Some(CursorStyle::Crosshair),
            None if self.space => Some(CursorStyle::OpenHand),
            None => None,
        };
        let s = move |v: f32| px(v * z);
        let schema = &self.schema;
        let in_diff = self.diff.is_some();
        let dv: Option<Rc<DiffView>> = self.diff.as_ref().map(|d| d.view.clone());
        let focus_sub: Option<schema::FocusSubgraph> = if self.focus_mode {
            // bloco selecionado semeia com as tabelas que esconde
            let blocks = self
                .selected_blocks
                .iter()
                .filter_map(|b| schema.groups.iter().find(|g| &g.name == b));
            let seeds: std::collections::HashSet<String> = self
                .selection()
                .into_iter()
                .chain(blocks.flat_map(|g| {
                    g.tables
                        .iter()
                        .filter_map(|t| schema.table(t).map(schema::Table::qualified_name))
                }))
                .collect();
            (!seeds.is_empty()).then(|| schema.neighborhood(&seeds, self.focus_depth))
        } else {
            None
        };
        let f = Frame {
            now,
            z,
            pan_x,
            pan_y,
            in_diff,
            dv,
            focus_sub,
        };
        // arestas coluna→coluna: âncoras locais ao canvas + cardinalidade + destaque
        self.validate_routes();
        let mut edges = self.screen_edges(g, &f, window, cx);
        // ligações dos blocos (grupos recolhidos), com contador nas agrupadas
        let (block_edges, block_lineage, link_counts) = self.screen_block_links(g, &f, window, cx);
        edges.extend(block_edges);
        // alça da relação selecionada: ponto da curva em t=0.5
        let handle = self
            .selected_edge()
            .map(|(_, _, _, m)| point(px(m.x * z + pan_x), px(m.y * z + pan_y)));
        // rótulos N/1: 9px para dentro da aresta, acima da linha (centrados numa caixa de 12px)
        let labels: Vec<(Point<Pixels>, &'static str, f32, f32)> = edges
            .iter()
            .flat_map(|e| {
                [(e.a, e.sa, e.ends.0), (e.b, e.sb, e.ends.1)]
                    .into_iter()
                    .filter(|(_, _, text)| !text.is_empty())
                    .map(|(p, side, text)| {
                        (
                            point(p.x + px((side * 11. - 6.) * z), p.y - px(17. * z)),
                            text,
                            e.lit,
                            e.dim,
                        )
                    })
            })
            .collect();
        // relação sendo arrastada: linha provisória da coluna de origem até o cursor;
        // tracejada em aviso enquanto o alvo é inválido, acento contínuo sobre um alvo válido
        let pending = if let Some(Drag::Link { from, now }) = &self.drag
            && let (Some(t), Some(&(x, y))) =
                (self.drawn_schema().table(&from.0), self.pos.get(&from.0))
            && let Some(slot) = t.column_slot(&from.1)
        {
            let a = point(
                px((x + CARD_W) * z + pan_x),
                px((y + slot_offset_y(slot)) * z + pan_y),
            );
            let b = point(px(now.0 * z + pan_x), px(now.1 * z + pan_y));
            Some((a, b, self.link_target(from, *now).is_some()))
        } else {
            None
        };
        let removed_edges = self.removed_edges(&f);
        let mut lineage_edges = self.screen_lineage_edges(g, &f);
        lineage_edges.extend(block_lineage);
        let to_local_pt = |x: f32, y: f32| point(px(x * f.z + f.pan_x), px(y * f.z + f.pan_y));
        let snap_guides: Vec<(Point<Pixels>, Point<Pixels>)> = self
            .snap_guides
            .iter()
            .map(|guide| match guide.axis {
                layout::GuideAxis::Vertical => (
                    to_local_pt(guide.coord, guide.start),
                    to_local_pt(guide.coord, guide.end),
                ),
                layout::GuideAxis::Horizontal => (
                    to_local_pt(guide.start, guide.coord),
                    to_local_pt(guide.end, guide.coord),
                ),
            })
            .collect();
        let mut root = self.input_root(cx);
        root = root.child(Self::vector_layer(
            VectorScene {
                drag_cursor,
                edges,
                lineage_edges,
                removed_edges,
                handle,
                pending,
                snap_guides,
            },
            g,
            &f,
            cx,
        ));

        for (at, text, lit, dim) in labels {
            root = root.child(
                div()
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .w(s(12.))
                    .text_center()
                    .text_size(s(10.))
                    .font_family(FONT_MONO)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(motion::color(g.text_faint, g.accent, lit))
                    .opacity(dim)
                    .child(text),
            );
        }

        root = root.children(self.group_frames(g, &f, cx));
        root = root.children(self.table_cards(g, &f, window, cx));
        root = root.children(self.group_blocks(g, &f, cx));
        root = root.children(Self::link_count_badges(g, &f, link_counts));
        root = root.children(self.enum_cards(g, &f, window, cx));
        root = root.children(self.ghost_cards(g, &f));
        if let Some(Drag::Marquee { start, now }) = &self.drag {
            let (x0, y0) = (start.0.min(now.0), start.1.min(now.1));
            let (w, h) = ((start.0 - now.0).abs(), (start.1 - now.1).abs());
            root = root.child(
                div()
                    .absolute()
                    .left(px(x0 * z + pan_x))
                    .top(px(y0 * z + pan_y))
                    .w(px(w * z))
                    .h(px(h * z))
                    .border_1()
                    .border_color(g.accent)
                    .bg(g.accent.opacity(0.08)),
            );
        }
        root = root.children(self.overlays(g, window, cx));
        if let Some(d) = &self.diff {
            root = root.child(Self::diff_panel(d, g, cx));
        }
        if let Some((menu, position)) = &self.context_menu {
            root = root.child(
                deferred(
                    anchored().child(
                        div()
                            .w(window.bounds().size.width)
                            .h(window.bounds().size.height)
                            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                            .child(
                                anchored()
                                    .position(*position)
                                    .snap_to_window_with_margin(px(8.))
                                    .child(motion::enter(
                                        ("context-menu-enter", menu.entity_id()),
                                        div().relative().child(menu.clone()),
                                    )),
                            ),
                    ),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            );
        }
        root.into_any_element()
    }

    /// Arestas coluna→coluna em coordenadas de tela, com destaque, esmaecimento e cor do diff.
    pub(super) fn screen_edges(
        &self,
        g: &Glass,
        f: &Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Edge> {
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let (dv, focus_sub) = (&f.dv, &f.focus_sub);
        let diff_dim = |status: Option<DiffStatus>| f.diff_dim(status);
        let schema = &self.schema;
        schema
            .refs
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let geom = self.ref_geom(i)?;
                let (source_key, target_key, key, _, auto, segs) = &*geom;
                // lado dos rótulos pela curva automática: o estilo não move rótulos/portas
                let [a, c1, c2, b] = *auto;
                let sa = (c1.x - a.x).signum();
                let sb = (c2.x - b.x).signum();
                let pts: Vec<_> = segs
                    .iter()
                    .map(|c| c.map(|p| point(px(p.x * z + pan_x), px(p.y * z + pan_y))))
                    .collect();
                let ends = ref_ends(r.kind);
                let is_sel_ref = self.is_selected_ref(source_key, r, target_key);
                let lit =
                    is_sel_ref || self.is_selected(source_key) || self.is_selected(target_key);
                let lit = motion::value(
                    SharedString::from(format!("edge-light:{key}")),
                    f32::from(lit),
                    motion::BASE,
                    window,
                    cx,
                );
                let status = dv.as_ref().and_then(|v| v.ref_status(r));
                let dim = match &focus_sub {
                    Some(sub) if !sub.ref_indices.contains(&i) => FOCUS_DIM,
                    _ => 1.0,
                } * diff_dim(status);
                Some(Edge {
                    a: pts.first()?[0],
                    b: pts.last()?[3],
                    sa,
                    sb,
                    pts,
                    lit,
                    dim,
                    ends,
                    tint: status.map(|st| diff_color(g, st)),
                })
            })
            .collect()
    }

    /// Arestas de linhagem (`Dep`) em coordenadas de tela, roteadas ortogonalmente (D10).
    pub(super) fn screen_lineage_edges(&self, g: &Glass, f: &Frame) -> Vec<LineageEdgeDraw> {
        if !self.show_lineage || self.schema.deps.is_empty() {
            return Vec::new();
        }
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let default_color = hex(TABLE_COLORS[1].1).unwrap_or(g.link);
        let schema = self.drawn_schema();
        let obstacles: Vec<layout::Rect> =
            self.visible_rects().into_iter().map(|(_, r)| r).collect();
        let anchor_y = |t: &schema::Table, y: f32, col: Option<&str>| -> f32 {
            let slot = col.and_then(|c| t.column_slot(c));
            y + slot_offset_y(slot.unwrap_or(schema::ColumnSlot::Hidden))
        };
        let mut out = Vec::new();
        for dep in &self.schema.deps {
            let color = dep.color.as_deref().and_then(hex).unwrap_or(default_color);
            for edge in &dep.edges {
                let Some(up_t) =
                    schema.table_by(edge.upstream.schema.as_deref(), &edge.upstream.table)
                else {
                    continue;
                };
                let Some(dn_t) =
                    schema.table_by(edge.downstream.schema.as_deref(), &edge.downstream.table)
                else {
                    continue;
                };
                // ponta escondida em um bloco: a aresta entra na ligação agrupada do bloco
                if self.is_hidden(&up_t.qualified_name()) || self.is_hidden(&dn_t.qualified_name())
                {
                    continue;
                }
                let (Some(&(ux, uy)), Some(&(dx, dy))) = (
                    self.pos.get(&up_t.qualified_name()),
                    self.pos.get(&dn_t.qualified_name()),
                ) else {
                    continue;
                };
                let up_r = layout::Rect {
                    x: ux,
                    y: uy,
                    w: CARD_W,
                    h: layout::card_h(up_t.columns.len()),
                };
                let dn_r = layout::Rect {
                    x: dx,
                    y: dy,
                    w: CARD_W,
                    h: layout::card_h(dn_t.columns.len()),
                };
                let (_, _, _, sb, pts) = layout::route_lineage_edge(
                    up_r,
                    anchor_y(up_t, uy, edge.upstream.column.as_deref()),
                    dn_r,
                    anchor_y(dn_t, dy, edge.downstream.column.as_deref()),
                    &obstacles,
                    LINEAGE_ROUTE_GAP_PX,
                );
                let screen_pts = pts
                    .into_iter()
                    .map(|p| point(px(p.x * z + pan_x), px(p.y * z + pan_y)))
                    .collect();
                out.push(LineageEdgeDraw {
                    pts: screen_pts,
                    sb,
                    color,
                });
            }
        }
        out
    }

    /// Modo Comparar: relações removidas, retas entre as linhas das colunas (tela).
    pub(super) fn removed_edges(&self, f: &Frame) -> Vec<(Point<Pixels>, Point<Pixels>)> {
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let schema = &self.schema;
        self.diff
            .as_ref()
            .map(|d| {
                let pos = self.positions();
                let at = |q: &str| pos.get(q).or_else(|| d.ghost_tables.get(q)).copied();
                let row_y = |(_, y): (f32, f32), row: usize| {
                    y + HEADER_H + CARD_ROWS_TOP_PAD + ROW_H * (row as f32 + 0.5)
                };
                d.view
                    .refs
                    .values()
                    .filter(|rd| rd.status == DiffStatus::Removed)
                    .filter_map(|rd| {
                        let (fq, tq) = (rd.r.from.qualified_table(), rd.r.to.qualified_table());
                        let (a, b) = (at(&fq)?, at(&tq)?);
                        let fr = crate::diff_view::column_row(
                            &fq,
                            rd.r.from.primary_column(),
                            &schema.tables,
                            &d.view,
                        )?;
                        let tr = crate::diff_view::column_row(
                            &tq,
                            rd.r.to.primary_column(),
                            &schema.tables,
                            &d.view,
                        )?;
                        let rightward = b.0 >= a.0;
                        let ax = if rightward { a.0 + CARD_W } else { a.0 };
                        let bx = if rightward { b.0 } else { b.0 + CARD_W };
                        let to_screen =
                            |x: f32, y: f32| point(px(x * z + pan_x), px(y * z + pan_y));
                        Some((to_screen(ax, row_y(a, fr)), to_screen(bx, row_y(b, tr))))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Camada vetorial: grade de pontos, arestas, relações removidas, alça e ligação provisória.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI vector layer builder; splitting obscures the scene hierarchy."
    )]
    fn vector_layer(
        scene: VectorScene,
        g: &Glass,
        f: &Frame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let VectorScene {
            drag_cursor,
            edges,
            lineage_edges,
            removed_edges,
            handle,
            pending,
            snap_guides,
        } = scene;
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let removed_color = g.danger.opacity(DIFF_GHOST_OPACITY);
        let warning = g.warning;
        let stroke = g.accent;
        // Traço das relações inativas.
        let line = g.rel_stroke;
        let surface = g.card;
        let dot = g.grid;
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                // informa origem/tamanho reais ao estado (usados por zoom e fit)
                entity.update(cx, |d, cx| {
                    if d.origin != bounds.origin || d.size != bounds.size {
                        d.resize_viewport(bounds.origin, bounds.size);
                        cx.notify();
                    }
                    // ajuste à tela assim que o tamanho real é conhecido (avisa o shell)
                    if d.needs_fit {
                        d.do_fit();
                        cx.notify();
                    }
                });
                if let Some(c) = drag_cursor {
                    window.set_window_cursor_style(c);
                }
                // grade de pontos que acompanha pan/zoom (some quando fica densa demais)
                // passo mínimo de 20 px: grade densa custava ~10 mil quads por quadro
                let mut step = 24. * z;
                while step < 20. {
                    step *= 2.;
                }
                let (ox, oy) = (pan_x.rem_euclid(step), pan_y.rem_euclid(step));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut y = oy;
                while y < h {
                    let mut x = ox;
                    while x < w {
                        let p = bounds.origin + point(px(x - 0.75), px(y - 0.75));
                        window.paint_quad(fill(Bounds::new(p, size(px(1.5), px(1.5))), dot));
                        x += step;
                    }
                    y += step;
                }
                for e in edges {
                    let (a, b) = (bounds.origin + e.a, bounds.origin + e.b);
                    let pts: Vec<_> = e.pts.iter().map(|c| c.map(|p| bounds.origin + p)).collect();
                    let color = e
                        .tint
                        .unwrap_or_else(|| motion::color(line, stroke, e.lit))
                        .opacity(e.dim);
                    // Halo sob o traço da relação ativa.
                    if e.lit > 0.
                        && let Some(path) = bezier(&pts, 8. * z)
                    {
                        window.paint_path(path, stroke.opacity(0.16 * e.lit * e.dim));
                    }
                    let w = (1.4 + 0.4 * e.lit) * z.max(0.5);
                    if let Some(path) = bezier(&pts, w) {
                        window.paint_path(path, color);
                    }
                    // ponto cheio na origem, anel (fundo do canvas) no destino
                    let r = (3. * z).max(2.);
                    window.paint_quad(
                        fill(
                            Bounds::new(a - point(px(r), px(r)), size(px(2. * r), px(2. * r))),
                            color,
                        )
                        .corner_radii(px(r)),
                    );
                    let r = (3.5 * z).max(2.5);
                    window.paint_quad(
                        fill(
                            Bounds::new(b - point(px(r), px(r)), size(px(2. * r), px(2. * r))),
                            surface,
                        )
                        .corner_radii(px(r))
                        .border_widths(px((1.5 * z).max(1.)))
                        .border_color(color),
                    );
                }
                for le in lineage_edges {
                    if le.pts.len() >= 2 {
                        let mut pb = PathBuilder::stroke(px(LINEAGE_EDGE_W_PX * z.max(0.5)));
                        pb = pb.dash_array(&[
                            px(LINEAGE_DASH_PX * z.max(0.5)),
                            px(LINEAGE_DASH_GAP_PX * z.max(0.5)),
                        ]);
                        pb.move_to(bounds.origin + le.pts[0]);
                        for pt in &le.pts[1..] {
                            pb.line_to(bounds.origin + *pt);
                        }
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, le.color);
                        }
                        if let Some(&tip_local) = le.pts.last() {
                            let tip = bounds.origin + tip_local;
                            let arr = LINEAGE_ARROW_PX * z.max(0.6);
                            let mut ab = PathBuilder::stroke(px(LINEAGE_EDGE_W_PX * z.max(0.5)));
                            ab.move_to(tip + point(px(le.sb * arr), px(-arr * 0.6)));
                            ab.line_to(tip);
                            ab.line_to(tip + point(px(le.sb * arr), px(arr * 0.6)));
                            if let Ok(apath) = ab.build() {
                                window.paint_path(apath, le.color);
                            }
                        }
                    }
                }
                for (a, b) in removed_edges {
                    let mut pb = PathBuilder::stroke(px(DIFF_EDGE_W_PX));
                    pb = pb.dash_array(&[px(DIFF_DASH_PX), px(DIFF_DASH_GAP_PX)]);
                    pb.move_to(bounds.origin + a);
                    pb.line_to(bounds.origin + b);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, removed_color);
                    }
                }
                if let Some(h) = handle {
                    // círculo de 10 px (tamanho fixo na tela): acento com aro da cor do cartão
                    let r = 5.;
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                bounds.origin + h - point(px(r), px(r)),
                                size(px(2. * r), px(2. * r)),
                            ),
                            stroke,
                        )
                        .corner_radii(px(r))
                        .border_widths(px(2.))
                        .border_color(surface),
                    );
                }
                if let Some((a, b, valid)) = pending {
                    let (a, b) = (bounds.origin + a, bounds.origin + b);
                    let mut pb = PathBuilder::stroke(px(1.6));
                    if !valid {
                        pb = pb.dash_array(&[px(5.), px(4.)]);
                    }
                    pb.move_to(a);
                    pb.line_to(b);
                    let color = if valid { stroke } else { warning };
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, color);
                    }
                    let r = (3. * z).max(2.);
                    let at = a - point(px(r), px(r));
                    window.paint_quad(
                        fill(Bounds::new(at, size(px(2. * r), px(2. * r))), color)
                            .corner_radii(px(r)),
                    );
                }
                for (a, b) in &snap_guides {
                    const SNAP_GUIDE_STROKE_PX: f32 = 1.2;
                    const SNAP_GUIDE_DASH_ON_PX: f32 = 4.;
                    const SNAP_GUIDE_DASH_OFF_PX: f32 = 3.;
                    let mut pb = PathBuilder::stroke(px(SNAP_GUIDE_STROKE_PX));
                    pb = pb.dash_array(&[px(SNAP_GUIDE_DASH_ON_PX), px(SNAP_GUIDE_DASH_OFF_PX)]);
                    pb.move_to(bounds.origin + *a);
                    pb.line_to(bounds.origin + *b);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, stroke);
                    }
                }
            },
        )
        .absolute()
        .size_full()
        .into_any_element()
    }
}

pub(super) fn bezier(segs: &[[Point<Pixels>; 4]], width: f32) -> Option<Path<Pixels>> {
    let mut pb = PathBuilder::stroke(px(width));
    pb.move_to(segs.first()?[0]);
    for pts in segs {
        pb.cubic_bezier_to(pts[3], pts[1], pts[2]);
    }
    pb.build().ok()
}
