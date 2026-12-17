//! Minimapa: transformação mundo → minimapa, pintura e arrasto/clique.

use crate::constants::DIFF_MINIMAP_GHOST_ALPHA;
use crate::diff_view::DiffStatus;
use crate::glass::{Glass, Mode, hex};
use gpui_kit::*;

use layout::{CARD_W, GROUP_PAD, card_h};

use super::diff_mode::{DiffSession, diff_color};
use super::layout_routing::{ENUM_W, enum_h, enum_key, group_color};
use super::overlays::float;
use super::{Diagram, Drag};

impl Diagram {
    /// Minimapa visível: escolha do usuário ou, sem ela, só em diagramas grandes (#251).
    pub fn minimap_visible(&self) -> bool {
        self.minimap_has_cards()
            && self.minimap_open.unwrap_or_else(|| {
                crate::canvas_geom::minimap_open_by_default(self.schema.tables.len())
            })
    }

    /// Alterna o minimapa a partir do que está na tela; a escolha passa a valer sobre o padrão.
    pub fn toggle_minimap(&mut self) {
        self.minimap_open = Some(!self.minimap_visible());
    }

    /// O minimapa tem o que mostrar: tabelas do esquema ou fantasmas do modo Comparar.
    pub(super) fn minimap_has_cards(&self) -> bool {
        !self.schema.tables.is_empty()
            || self
                .diff
                .as_ref()
                .is_some_and(|s| !s.ghost_tables.is_empty() || !s.ghost_enums.is_empty())
    }

    pub(super) fn minimap_transform(
        &self,
    ) -> Option<(crate::canvas_geom::MinimapTransform, (f32, f32, f32, f32))> {
        if !self.minimap_has_cards() {
            return None;
        }
        let (vw, vh) = (
            f32::from(self.size.width).max(1.0),
            f32::from(self.size.height).max(1.0),
        );
        let vp_x = -self.pan.0 / self.zoom;
        let vp_y = -self.pan.1 / self.zoom;
        let vp_w = vw / self.zoom;
        let vp_h = vh / self.zoom;
        let viewport = layout::Rect {
            x: vp_x,
            y: vp_y,
            w: vp_w,
            h: vp_h,
        };
        let (min_x, min_y, max_x, max_y) = crate::canvas_geom::world_bounds(
            std::iter::once(viewport).chain(self.content_rects(&self.pos)),
        )?;
        let margin = 40.0;
        let xf = crate::canvas_geom::MinimapTransform::compute(
            min_x - margin,
            min_y - margin,
            max_x + margin,
            max_y + margin,
            crate::canvas_geom::MINIMAP_W,
            crate::canvas_geom::MINIMAP_H,
            crate::canvas_geom::MINIMAP_PAD,
        );
        Some((xf, (vp_x, vp_y, vp_w, vp_h)))
    }

    pub(super) fn pan_from_minimap(&mut self, screen_pos: Point<Pixels>, grab: (f32, f32)) {
        let (Some(origin), Some(xf)) = (self.minimap_origin.get(), self.minimap_xform.get()) else {
            return;
        };
        let mx = f32::from(screen_pos.x - origin.x) - grab.0;
        let my = f32::from(screen_pos.y - origin.y) - grab.1;
        let (vw, vh) = (f32::from(self.size.width), f32::from(self.size.height));
        self.pan = xf.pan_for_map_point(mx, my, self.zoom, vw, vh);
    }

    /// Minimapa no canto inferior direito; grava a transformação usada pelo arrasto.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI minimap builder; splitting obscures the overlay hierarchy."
    )]
    pub(super) fn minimap_overlay(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (xf, vp_world) = self.minimap_transform()?;
        self.minimap_xform.set(Some(xf));
        let map_w = crate::canvas_geom::MINIMAP_W;
        let map_h = crate::canvas_geom::MINIMAP_H;
        let schema = self.drawn_schema();
        let dark = g.mode == Mode::Dark;
        let mut mm_groups: Vec<(f32, f32, f32, f32, Hsla)> = Vec::new();
        // grupo recolhido: só o bloco (pintado como tabela, na cor do grupo)
        let collapsed = self.shown_collapsed();
        for gr in schema
            .groups
            .iter()
            .filter(|gr| !collapsed.contains(&gr.name))
        {
            let members: Vec<_> = gr
                .tables
                .iter()
                .filter_map(|t| Some((self.pos.get(t)?, schema.table(t)?)))
                .collect();
            if members.is_empty() {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for ((x, y), t) in &members {
                x0 = x0.min(*x);
                y0 = y0.min(*y);
                x1 = x1.max(x + CARD_W);
                y1 = y1.max(y + card_h(t.columns.len()));
            }
            let pad = GROUP_PAD - 8.;
            let c = gr
                .color
                .as_deref()
                .and_then(hex)
                .unwrap_or_else(|| group_color(schema, &gr.name));
            let (mx0, my0) = xf.world_to_map(x0 - pad, y0 - pad - 8.);
            let (mx1, my1) = xf.world_to_map(x1 + pad, y1 + pad);
            mm_groups.push((mx0, my0, (mx1 - mx0).max(2.), (my1 - my0).max(2.), c));
        }
        let mut mm_tables: Vec<(f32, f32, f32, f32, Hsla, bool)> =
            Vec::with_capacity(schema.tables.len());
        for t in &schema.tables {
            let q = t.qualified_name();
            if self.is_hidden(&q) {
                continue;
            }
            let (x, y) = self
                .pos
                .get(&q)
                .copied()
                .unwrap_or(crate::constants::DEFAULT_CARD_POS);
            let grp = schema.group_of(&q);
            let tint = t
                .color
                .as_deref()
                .or_else(|| grp.and_then(|gr| gr.color.as_deref()))
                .and_then(hex)
                .or_else(|| grp.map(|gr| group_color(schema, &gr.name)))
                .unwrap_or(g.text_muted);
            let (mx0, my0) = xf.world_to_map(x, y);
            let (mx1, my1) = xf.world_to_map(x + CARD_W, y + card_h(t.columns.len()));
            mm_tables.push((
                mx0,
                my0,
                (mx1 - mx0).max(3.),
                (my1 - my0).max(3.),
                tint,
                self.is_selected(&q),
            ));
        }
        for (group, r) in self.block_rects() {
            let tint = schema
                .groups
                .iter()
                .find(|gr| gr.name == group)
                .and_then(|gr| gr.color.as_deref())
                .and_then(hex)
                .unwrap_or_else(|| group_color(schema, &group));
            let (mx0, my0) = xf.world_to_map(r.x, r.y);
            let (mx1, my1) = xf.world_to_map(r.x + r.w, r.y + r.h);
            mm_tables.push((
                mx0,
                my0,
                (mx1 - mx0).max(3.),
                (my1 - my0).max(3.),
                tint,
                self.selected_blocks.contains(&group),
            ));
        }
        let mut mm_enums: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(schema.enums.len());
        for en in &schema.enums {
            let key = enum_key(en);
            if let Some(&(x, y)) = self.pos.get(&key) {
                let (mx0, my0) = xf.world_to_map(x, y);
                let (mx1, my1) = xf.world_to_map(x + ENUM_W, y + enum_h(en));
                mm_enums.push((mx0, my0, (mx1 - mx0).max(3.), (my1 - my0).max(3.)));
            }
        }
        let mm_ghosts: Vec<(f32, f32, f32, f32)> = self
            .diff
            .as_ref()
            .map(DiffSession::ghost_rects)
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let (mx0, my0) = xf.world_to_map(r.x, r.y);
                let (mx1, my1) = xf.world_to_map(r.x + r.w, r.y + r.h);
                (mx0, my0, (mx1 - mx0).max(3.), (my1 - my0).max(3.))
            })
            .collect();
        let ghost_color = diff_color(g, DiffStatus::Removed);
        let (vp_left, vp_top) = xf.world_to_map(vp_world.0, vp_world.1);
        let (vp_right, vp_bottom) =
            xf.world_to_map(vp_world.0 + vp_world.2, vp_world.1 + vp_world.3);
        let vp_rect = (
            vp_left,
            vp_top,
            (vp_right - vp_left).max(8.),
            (vp_bottom - vp_top).max(6.),
        );
        let accent = g.accent;
        let muted = g.text_faint;
        let entity = cx.entity();
        Some(
            float(div().id("canvas-minimap"), g)
                .role(Role::Region)
                .aria_label(crate::i18n::t("Minimapa"))
                .absolute()
                .bottom(px(crate::canvas_geom::MINIMAP_BOTTOM_PX))
                .right(px(crate::canvas_geom::OVERLAY_RIGHT_PX))
                .w(px(map_w))
                .h(px(map_h))
                .overflow_hidden()
                .cursor_pointer()
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.interrupt_motion();
                        window.focus(&this.focus, cx);
                        let Some(origin) = this.minimap_origin.get() else {
                            return;
                        };
                        let mx = f32::from(e.position.x - origin.x);
                        let my = f32::from(e.position.y - origin.y);
                        let inside_vp = mx >= vp_rect.0
                            && mx <= vp_rect.0 + vp_rect.2
                            && my >= vp_rect.1
                            && my <= vp_rect.1 + vp_rect.3;
                        let grab = if inside_vp {
                            (
                                mx - (vp_rect.0 + vp_rect.2 * 0.5),
                                my - (vp_rect.1 + vp_rect.3 * 0.5),
                            )
                        } else {
                            (0.0, 0.0)
                        };
                        if !inside_vp {
                            this.pan_from_minimap(e.position, grab);
                        }
                        this.drag = Some(Drag::Minimap { grab });
                        cx.notify();
                    }),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            let d = entity.read(cx);
                            d.minimap_origin.set(Some(bounds.origin));
                            if let Some(map) = &d.tour_bounds {
                                crate::shell::guide_ui::record_tour_bounds(
                                    map,
                                    crate::guide::TourTarget::Minimap,
                                    bounds,
                                    window,
                                );
                            }
                            for &(x, y, w, h, c) in &mm_groups {
                                window.paint_quad(
                                    fill(
                                        Bounds::new(
                                            bounds.origin + point(px(x), px(y)),
                                            size(px(w), px(h)),
                                        ),
                                        c.opacity(if dark { 0.14 } else { 0.16 }),
                                    )
                                    .corner_radii(px(3.))
                                    .border_widths(px(1.))
                                    .border_color(c.opacity(0.35)),
                                );
                            }
                            for &(x, y, w, h) in &mm_enums {
                                window.paint_quad(
                                    fill(
                                        Bounds::new(
                                            bounds.origin + point(px(x), px(y)),
                                            size(px(w), px(h)),
                                        ),
                                        muted.opacity(0.45),
                                    )
                                    .corner_radii(px(2.)),
                                );
                            }
                            for &(x, y, w, h, c, sel) in &mm_tables {
                                window.paint_quad(
                                    fill(
                                        Bounds::new(
                                            bounds.origin + point(px(x), px(y)),
                                            size(px(w), px(h)),
                                        ),
                                        if sel { accent } else { c.opacity(0.75) },
                                    )
                                    .corner_radii(px(2.)),
                                );
                            }
                            for &(x, y, w, h) in &mm_ghosts {
                                window.paint_quad(
                                    fill(
                                        Bounds::new(
                                            bounds.origin + point(px(x), px(y)),
                                            size(px(w), px(h)),
                                        ),
                                        ghost_color.opacity(DIFF_MINIMAP_GHOST_ALPHA),
                                    )
                                    .corner_radii(px(2.)),
                                );
                            }
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        bounds.origin + point(px(vp_rect.0), px(vp_rect.1)),
                                        size(px(vp_rect.2), px(vp_rect.3)),
                                    ),
                                    accent.opacity(0.14),
                                )
                                .corner_radii(px(3.))
                                .border_widths(px(1.5))
                                .border_color(accent),
                            );
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }
}
