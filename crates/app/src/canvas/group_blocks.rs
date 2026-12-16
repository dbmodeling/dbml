//! Desenho dos grupos recolhidos (#196): o bloco (nome, cor, "N tabelas", botão de expandir e
//! presença da sala) e as ligações do bloco, agrupadas com contador (D5, D6).

use crate::constants::{
    GROUP_BLOCK_ARIA, GROUP_BLOCK_BG_ALPHA, GROUP_BLOCK_BORDER_ALPHA, GROUP_BLOCK_COUNT_PX,
    GROUP_BLOCK_GAP, GROUP_BLOCK_ICON_PX, GROUP_BLOCK_N_TABLES, GROUP_BLOCK_ONE_TABLE,
    GROUP_BLOCK_PAD, GROUP_BLOCK_RADIUS, GROUP_BLOCK_TITLE_PX, GROUP_EXPAND_BUTTON_ARIA,
    GROUP_LINK_COUNT_ARIA, GROUP_LINK_COUNT_DIGIT_W, GROUP_LINK_COUNT_H, GROUP_LINK_COUNT_PAD,
    GROUP_LINK_COUNT_PX, GROUP_PRESENCE_DOT, GROUP_PRESENCE_GAP, GROUP_PRESENCE_RING_PX,
    GROUP_TOGGLE_BUTTON, GROUP_TOGGLE_RADIUS, ID_GROUP_BLOCK_PREFIX, ID_GROUP_EXPAND_PREFIX,
    ID_GROUP_LINK_COUNT_PREFIX, LINEAGE_ROUTE_GAP_PX,
};
use crate::glass::{FONT_MONO, Glass, Mode, TABLE_COLORS, card_shadow, hex};
use crate::motion;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;

use layout::{LinkKind, NodeId, Pos, RefId, VisibleNode};
use schema::ColumnSlot;

use super::basic_edit::slot_offset_y;
use super::cards::sel_ring;
use super::layout_routing::group_color;
use super::render::{Edge, FOCUS_DIM, Frame, LineageEdgeDraw, ref_ends};
use super::{Curve, Diagram, Drag, Tool};

/// Ligação de um bloco em coordenadas de mundo.
pub(super) struct BlockLink {
    pub(super) kind: LinkKind,
    /// relações (ou arestas de linhagem) agrupadas; contador visível quando maior que 1
    pub(super) count: usize,
    pub(super) refs: Vec<RefId>,
    pub(super) from: NodeId,
    pub(super) to: NodeId,
    /// cardinalidade nas pontas; vazia na ligação agrupada (D5)
    pub(super) ends: (&'static str, &'static str),
    /// relação: trechos desenhados e curva automática (lado dos rótulos)
    pub(super) segs: Vec<Curve>,
    pub(super) auto: Option<Curve>,
    /// linhagem: polilinha ortogonal e lado de entrada da seta
    pub(super) poly: Vec<Pos>,
    pub(super) sb: f32,
}

/// Contador de uma ligação agrupada, já em coordenadas locais ao canvas.
pub(super) struct LinkCount {
    pub(super) at: Point<Pixels>,
    pub(super) count: usize,
    pub(super) lit: f32,
    pub(super) dim: f32,
}

impl Diagram {
    /// Ligações que tocam um bloco, roteadas em volta dos nós visíveis. Não são editáveis: não
    /// entram no acerto do mouse nem têm alça.
    pub(super) fn block_links(&self) -> Vec<BlockLink> {
        if self.shown_collapsed().is_empty() {
            return Vec::new();
        }
        let graph = self.visible();
        let schema = self.drawn_schema();
        let rect_of: HashMap<NodeId, layout::Rect> =
            graph.nodes.iter().map(|n| (n.id(), n.rect())).collect();
        let is_block = |id: &NodeId| matches!(id, NodeId::GroupBlock(_));
        // ponto de ancoragem: meio do bloco; na tabela, a coluna (relação única) ou o cabeçalho
        let anchor = |node: &NodeId, rect: layout::Rect, column: Option<&str>| match node {
            NodeId::GroupBlock(_) => rect.y + rect.h / 2.,
            NodeId::Table(name) => {
                let slot = column
                    .and_then(|c| schema.table(name)?.column_slot(c))
                    .unwrap_or(ColumnSlot::Hidden);
                rect.y + slot_offset_y(slot)
            }
        };
        let mut out = Vec::new();
        for link in graph
            .links
            .iter()
            .filter(|l| is_block(&l.from) || is_block(&l.to))
        {
            if link.kind == LinkKind::Lineage && !self.show_lineage {
                continue;
            }
            let (Some(&fr), Some(&tr)) = (rect_of.get(&link.from), rect_of.get(&link.to)) else {
                continue;
            };
            let obstacles: Vec<layout::Rect> = rect_of
                .iter()
                .filter(|(id, _)| **id != link.from && **id != link.to)
                .map(|(_, r)| *r)
                .collect();
            let single = link.count() == 1;
            let mut item = BlockLink {
                kind: link.kind,
                count: link.count(),
                refs: link.refs.clone(),
                from: link.from.clone(),
                to: link.to.clone(),
                ends: ("", ""),
                segs: Vec::new(),
                auto: None,
                poly: Vec::new(),
                sb: 0.,
            };
            match link.refs.first() {
                Some(RefId::Relation(i)) => {
                    let Some(r) = schema.refs.get(*i) else {
                        continue;
                    };
                    let col = |c: &str| single.then_some(c).map(str::to_owned);
                    let (fc, tc) = (col(&r.from.column), col(&r.to.column));
                    let ay = anchor(&link.from, fr, fc.as_deref());
                    let by = anchor(&link.to, tr, tc.as_deref());
                    item.auto = Some(diagram_export::relation_curve(fr.x, ay, tr.x, by));
                    item.segs = diagram_export::relation_segments(fr.x, ay, tr.x, by, &obstacles);
                    if single {
                        item.ends = ref_ends(r.kind);
                    }
                }
                Some(RefId::Lineage { dep, edge }) => {
                    let Some(e) = schema.deps.get(*dep).and_then(|d| d.edges.get(*edge)) else {
                        continue;
                    };
                    let up = e.upstream.column.as_deref().filter(|_| single);
                    let down = e.downstream.column.as_deref().filter(|_| single);
                    let ay = anchor(&link.from, fr, up);
                    let by = anchor(&link.to, tr, down);
                    let (_, _, _, sb, pts) = layout::route_lineage_edge(
                        fr,
                        ay,
                        tr,
                        by,
                        &obstacles,
                        LINEAGE_ROUTE_GAP_PX,
                    );
                    item.poly = pts;
                    item.sb = sb;
                }
                None => continue,
            }
            out.push(item);
        }
        out
    }

    /// Ligações dos blocos prontas para a camada vetorial, com os contadores das agrupadas.
    pub(super) fn screen_block_links(
        &self,
        g: &Glass,
        f: &Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<Edge>, Vec<LineageEdgeDraw>, Vec<LinkCount>) {
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let to_screen = |p: Pos| point(px(p.x * z + pan_x), px(p.y * z + pan_y));
        let lineage_color = hex(TABLE_COLORS[1].1).unwrap_or(g.link);
        let touches_selection = |id: &NodeId| match id {
            NodeId::Table(name) => self.is_selected(name),
            NodeId::GroupBlock(group) => self.selected_blocks.contains(group),
        };
        let (mut edges, mut lineage, mut counts) = (Vec::new(), Vec::new(), Vec::new());
        for link in self.block_links() {
            let dim = match &f.focus_sub {
                Some(sub)
                    if !link.refs.iter().any(
                        |r| matches!(r, RefId::Relation(i) if sub.ref_indices.contains(i)),
                    ) =>
                {
                    FOCUS_DIM
                }
                _ => 1.0,
            };
            let lit = motion::value(
                SharedString::from(format!("block-link:{:?}:{:?}", link.from, link.to)),
                f32::from(touches_selection(&link.from) || touches_selection(&link.to)),
                motion::BASE,
                window,
                cx,
            );
            let mid = match link.kind {
                LinkKind::Relation => {
                    let Some([a, c1, c2, b]) = link.auto else {
                        continue;
                    };
                    let pts: Vec<[Point<Pixels>; 4]> =
                        link.segs.iter().map(|c| c.map(to_screen)).collect();
                    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
                        continue;
                    };
                    let mid = diagram_export::curve_mid(&link.segs[link.segs.len() / 2]);
                    edges.push(Edge {
                        a: first[0],
                        b: last[3],
                        sa: (c1.x - a.x).signum(),
                        sb: (c2.x - b.x).signum(),
                        pts,
                        lit,
                        dim,
                        ends: link.ends,
                        tint: None,
                    });
                    mid
                }
                LinkKind::Lineage => {
                    if link.poly.len() < 2 {
                        continue;
                    }
                    let mid = link.poly[link.poly.len() / 2];
                    lineage.push(LineageEdgeDraw {
                        pts: link.poly.iter().copied().map(to_screen).collect(),
                        sb: link.sb,
                        color: lineage_color,
                    });
                    mid
                }
            };
            if link.count > 1 {
                counts.push(LinkCount {
                    at: to_screen(mid),
                    count: link.count,
                    lit,
                    dim,
                });
            }
        }
        (edges, lineage, counts)
    }

    /// Selos com o contador das ligações agrupadas, centrados no meio da ligação.
    pub(super) fn link_count_badges(
        g: &Glass,
        f: &Frame,
        counts: Vec<LinkCount>,
    ) -> Vec<Stateful<Div>> {
        let s = move |v: f32| px(v * f.z);
        counts
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let text = c.count.to_string();
                let w = GROUP_LINK_COUNT_DIGIT_W * text.len() as f32 + 2. * GROUP_LINK_COUNT_PAD;
                div()
                    .id(SharedString::from(format!(
                        "{ID_GROUP_LINK_COUNT_PREFIX}-{i}"
                    )))
                    .aria_label(crate::i18n::t(GROUP_LINK_COUNT_ARIA).replace("{}", &text))
                    .absolute()
                    .left(c.at.x - s(w / 2.))
                    .top(c.at.y - s(GROUP_LINK_COUNT_H / 2.))
                    .min_w(s(w))
                    .h(s(GROUP_LINK_COUNT_H))
                    .px(s(GROUP_LINK_COUNT_PAD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(s(GROUP_LINK_COUNT_H / 2.))
                    .border_1()
                    .border_color(motion::color(g.edge, g.accent, c.lit))
                    .bg(g.card)
                    .font_family(FONT_MONO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(s(GROUP_LINK_COUNT_PX))
                    .text_color(motion::color(g.text_muted, g.accent, c.lit))
                    .opacity(c.dim)
                    .child(text)
            })
            .collect()
    }

    /// Blocos dos grupos recolhidos (acima das tabelas): clique seleciona, arrastar move o grupo,
    /// duplo clique ou o botão expandem.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI block builder; splitting obscures the block hierarchy."
    )]
    pub(super) fn group_blocks(
        &self,
        g: &Glass,
        f: &Frame,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        if self.shown_collapsed().is_empty() {
            return Vec::new();
        }
        let (z, pan_x, pan_y) = (f.z, f.pan_x, f.pan_y);
        let s = move |v: f32| px(v * z);
        let schema = self.drawn_schema();
        let dark = g.mode == Mode::Dark;
        let pick = |(on_dark, on_light): (f32, f32)| if dark { on_dark } else { on_light };
        let locked = self.layout_locked();
        let graph = self.visible();
        let mut out = Vec::new();
        for node in &graph.nodes {
            let VisibleNode::GroupBlock {
                group,
                rect,
                color,
                table_count,
            } = node
            else {
                continue;
            };
            let c = color
                .as_deref()
                .and_then(hex)
                .unwrap_or_else(|| group_color(schema, group));
            let selected = self.selected_blocks.contains(group);
            let dim = f.focus_sub.as_ref().map_or(1.0, |sub| {
                if self.block_in_focus(sub, group) {
                    1.0
                } else {
                    FOCUS_DIM
                }
            });
            let count_label = if *table_count == 1 {
                crate::i18n::t(GROUP_BLOCK_ONE_TABLE).to_string()
            } else {
                crate::i18n::t(GROUP_BLOCK_N_TABLES).replace("{}", &table_count.to_string())
            };
            let presence = self.block_presence(group);
            let ring = presence.first().and_then(|(_, color)| hex(color));
            let name = group.clone();
            let expand_name = group.clone();
            let block = div()
                .id(SharedString::from(format!(
                    "{ID_GROUP_BLOCK_PREFIX}-{group}"
                )))
                .role(Role::Group)
                .aria_label(
                    crate::i18n::t(GROUP_BLOCK_ARIA)
                        .replacen("{}", group, 1)
                        .replacen("{}", &count_label, 1),
                )
                .absolute()
                .left(px(rect.x * z + pan_x))
                .top(px(rect.y * z + pan_y))
                .w(s(rect.w))
                .h(s(rect.h))
                .rounded(s(GROUP_BLOCK_RADIUS))
                .bg(g.card)
                .border_1()
                .border_color(ring.unwrap_or_else(|| c.opacity(pick(GROUP_BLOCK_BORDER_ALPHA))))
                .opacity(dim)
                .shadow({
                    let mut sh = vec![card_shadow(g.mode)];
                    if selected {
                        sh.push(sel_ring(g));
                    }
                    if let Some(ring) = ring {
                        sh.push(BoxShadow {
                            color: ring,
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(GROUP_PRESENCE_RING_PX),
                            inset: false,
                        });
                    }
                    sh
                })
                .when(
                    self.tool == Tool::Select && !f.in_diff && !locked,
                    gpui_kit::Styled::cursor_move,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        if this.tool == Tool::Hand || this.space || this.diff.is_some() {
                            return;
                        }
                        this.interrupt_motion();
                        window.focus(&this.focus, cx);
                        if e.click_count >= 2 {
                            // duplo clique: expande (um passo de desfazer)
                            this.toggle_group(&name);
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        if !(e.modifiers.shift && this.selected_blocks.contains(&name)) {
                            this.select_block(&name, e.modifiers.shift);
                        }
                        let start = this.pos.clone();
                        if this.begin_drag(Drag::Group {
                            name: name.clone(),
                            last: this.to_world(e.position),
                        }) {
                            this.drag_start_pos = Some(start);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .size_full()
                        .rounded(s(GROUP_BLOCK_RADIUS))
                        .bg(c.opacity(pick(GROUP_BLOCK_BG_ALPHA)))
                        .p(s(GROUP_BLOCK_PAD))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(s(GROUP_BLOCK_GAP))
                                .child(
                                    Icon::new(IconName::Layers)
                                        .size(s(GROUP_BLOCK_ICON_PX))
                                        .text_color(c),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(s(GROUP_BLOCK_TITLE_PX))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(g.text)
                                        .child(group.clone()),
                                )
                                .child(
                                    toggle_button(
                                        format!("{ID_GROUP_EXPAND_PREFIX}-{group}"),
                                        crate::i18n::t(GROUP_EXPAND_BUTTON_ARIA)
                                            .replace("{}", group),
                                        IconName::ChevronRight,
                                        c,
                                        z,
                                    )
                                    .when(!locked, |d| {
                                        d.on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                                                this.toggle_group(&expand_name);
                                                cx.stop_propagation();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(s(GROUP_BLOCK_COUNT_PX))
                                .text_color(g.text_muted)
                                .child(count_label)
                                .child(div().flex().gap(s(GROUP_PRESENCE_GAP)).children(
                                    presence.iter().map(|(peer, color)| {
                                        presence_dot(peer, hex(color).unwrap_or(g.accent), z)
                                    }),
                                )),
                        ),
                );
            out.push(block);
        }
        out
    }
}

/// Botão quadrado de recolher/expandir (etiqueta da moldura e bloco), na cor do grupo.
pub(super) fn toggle_button(
    id: String,
    label: String,
    icon: IconName,
    color: Hsla,
    z: f32,
) -> Stateful<Div> {
    let s = move |v: f32| px(v * z);
    div()
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .size(s(GROUP_TOGGLE_BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .rounded(s(GROUP_TOGGLE_RADIUS))
        .cursor_pointer()
        .text_color(color)
        .hover(move |d| d.bg(color.opacity(GROUP_BLOCK_BG_ALPHA.0)))
        .child(Icon::new(icon).size(s(GROUP_BLOCK_ICON_PX)))
}

/// Ponto com a inicial de um participante da sala que está numa tabela escondida no bloco.
fn presence_dot(peer: &str, color: Hsla, z: f32) -> Div {
    let s = move |v: f32| px(v * z);
    let initial: String = peer.chars().take(1).collect::<String>().to_uppercase();
    div()
        .size(s(GROUP_PRESENCE_DOT))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color)
        .text_color(gpui_kit::white())
        .text_size(s(GROUP_PRESENCE_DOT / 2.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initial)
}
