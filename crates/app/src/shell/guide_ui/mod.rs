//! Overlay do Tour Guiado (*Spotlight Tour*) e Modal de Novidades (*What's New*) no Desktop GPUI.

mod tour_overlay;
mod whats_new;

use super::{Pane, Shell};
use crate::actions::{ShowTour, ShowWhatsNew};
use crate::constants::{
    ENV_NO_GUIDE, ENV_PRESELECT, TOUR_ARROW_MIN_OFFSET_PX, TOUR_BOUNDS_EPSILON_PX,
    TOUR_CARD_GAP_PX, TOUR_CARD_H_PX, TOUR_CARD_W_PX, TOUR_HOLE_PAD_PX, TOUR_VIEWPORT_MARGIN_PX,
};
use crate::guide::{StartupGuide, TourPlacement, TourTarget, decide_startup_guide, product_guide};
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Default)]
pub struct TourBoundsState {
    pub rects: HashMap<TourTarget, BoxRect>,
    pub active_target: Option<TourTarget>,
}

pub type TourBoundsMap = Rc<RefCell<TourBoundsState>>;

/// Registra o `Bounds<Pixels>` real medido pelo layout do GPUI para um alvo do tour.
pub fn record_tour_bounds(
    map: &TourBoundsMap,
    target: TourTarget,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let rect = BoxRect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    };
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let mut state = map.borrow_mut();
    let changed = state.rects.get(&target).is_none_or(|prev| {
        (prev.x - rect.x).abs() > TOUR_BOUNDS_EPSILON_PX
            || (prev.y - rect.y).abs() > TOUR_BOUNDS_EPSILON_PX
            || (prev.w - rect.w).abs() > TOUR_BOUNDS_EPSILON_PX
            || (prev.h - rect.h).abs() > TOUR_BOUNDS_EPSILON_PX
    });
    if changed {
        state.rects.insert(target, rect);
        if state.active_target == Some(target) {
            window.refresh();
        }
    }
}

/// Elemento invisível anexado como filho de um controle real para capturar seu `Bounds<Pixels>`.
pub fn track_tour_anchor(target: TourTarget, map: TourBoundsMap) -> AnyElement {
    canvas(
        move |bounds, window, _| {
            record_tour_bounds(&map, target, bounds, window);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArrowSide {
    Top,
    Bottom,
    Left,
    Right,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CardLayout {
    pub x: f32,
    pub y: f32,
    pub arrow: ArrowSide,
    pub arrow_offset: f32,
}

fn pick_tour_side(t: BoxRect, preferred: TourPlacement, vp_w: f32, vp_h: f32) -> TourPlacement {
    let fits = |side: TourPlacement| match side {
        TourPlacement::Bottom => {
            t.y + t.h
                + TOUR_HOLE_PAD_PX
                + TOUR_CARD_GAP_PX
                + TOUR_CARD_H_PX
                + TOUR_VIEWPORT_MARGIN_PX
                <= vp_h
        }
        TourPlacement::Top => {
            t.y - TOUR_HOLE_PAD_PX - TOUR_CARD_GAP_PX - TOUR_CARD_H_PX - TOUR_VIEWPORT_MARGIN_PX
                >= 0.0
        }
        TourPlacement::Right => {
            t.x + t.w
                + TOUR_HOLE_PAD_PX
                + TOUR_CARD_GAP_PX
                + TOUR_CARD_W_PX
                + TOUR_VIEWPORT_MARGIN_PX
                <= vp_w
        }
        TourPlacement::Left => {
            t.x - TOUR_HOLE_PAD_PX - TOUR_CARD_GAP_PX - TOUR_CARD_W_PX - TOUR_VIEWPORT_MARGIN_PX
                >= 0.0
        }
        TourPlacement::Center => true,
    };
    let order = match preferred {
        TourPlacement::Bottom => [
            TourPlacement::Bottom,
            TourPlacement::Top,
            TourPlacement::Right,
            TourPlacement::Left,
        ],
        TourPlacement::Top => [
            TourPlacement::Top,
            TourPlacement::Bottom,
            TourPlacement::Right,
            TourPlacement::Left,
        ],
        TourPlacement::Right => [
            TourPlacement::Right,
            TourPlacement::Left,
            TourPlacement::Bottom,
            TourPlacement::Top,
        ],
        TourPlacement::Left | TourPlacement::Center => [
            TourPlacement::Left,
            TourPlacement::Right,
            TourPlacement::Bottom,
            TourPlacement::Top,
        ],
    };
    order.into_iter().find(|&s| fits(s)).unwrap_or(order[0])
}

/// Calcula a posição do card popover e o lado da seta sem sair dos limites da janela.
pub(super) fn compute_card_layout(
    target: Option<BoxRect>,
    preferred: TourPlacement,
    vp_w: f32,
    vp_h: f32,
) -> CardLayout {
    let clamp = |v: f32, lo: f32, hi: f32| v.clamp(lo, hi.max(lo));
    let Some(t) = target.filter(|r| r.w > 0.0 && r.h > 0.0 && preferred != TourPlacement::Center)
    else {
        return CardLayout {
            x: clamp(
                (vp_w - TOUR_CARD_W_PX) * 0.5,
                TOUR_VIEWPORT_MARGIN_PX,
                vp_w - TOUR_CARD_W_PX - TOUR_VIEWPORT_MARGIN_PX,
            ),
            y: clamp(
                (vp_h - TOUR_CARD_H_PX) * 0.5,
                TOUR_VIEWPORT_MARGIN_PX,
                vp_h - TOUR_CARD_H_PX - TOUR_VIEWPORT_MARGIN_PX,
            ),
            arrow: ArrowSide::None,
            arrow_offset: 0.0,
        };
    };

    let cx = t.x + t.w * 0.5;
    let cy = t.y + t.h * 0.5;
    let side = pick_tour_side(t, preferred, vp_w, vp_h);
    match side {
        TourPlacement::Bottom | TourPlacement::Top => {
            let x = clamp(
                cx - TOUR_CARD_W_PX * 0.5,
                TOUR_VIEWPORT_MARGIN_PX,
                vp_w - TOUR_CARD_W_PX - TOUR_VIEWPORT_MARGIN_PX,
            );
            let y = if side == TourPlacement::Bottom {
                clamp(
                    t.y + t.h + TOUR_HOLE_PAD_PX + TOUR_CARD_GAP_PX,
                    TOUR_VIEWPORT_MARGIN_PX,
                    vp_h - TOUR_CARD_H_PX - TOUR_VIEWPORT_MARGIN_PX,
                )
            } else {
                clamp(
                    t.y - TOUR_HOLE_PAD_PX - TOUR_CARD_GAP_PX - TOUR_CARD_H_PX,
                    TOUR_VIEWPORT_MARGIN_PX,
                    vp_h - TOUR_CARD_H_PX - TOUR_VIEWPORT_MARGIN_PX,
                )
            };
            CardLayout {
                x,
                y,
                arrow: if side == TourPlacement::Bottom {
                    ArrowSide::Top
                } else {
                    ArrowSide::Bottom
                },
                arrow_offset: clamp(
                    cx - x,
                    TOUR_ARROW_MIN_OFFSET_PX,
                    TOUR_CARD_W_PX - TOUR_ARROW_MIN_OFFSET_PX,
                ),
            }
        }
        _ => {
            let x = if side == TourPlacement::Right {
                clamp(
                    t.x + t.w + TOUR_HOLE_PAD_PX + TOUR_CARD_GAP_PX,
                    TOUR_VIEWPORT_MARGIN_PX,
                    vp_w - TOUR_CARD_W_PX - TOUR_VIEWPORT_MARGIN_PX,
                )
            } else {
                clamp(
                    t.x - TOUR_HOLE_PAD_PX - TOUR_CARD_GAP_PX - TOUR_CARD_W_PX,
                    TOUR_VIEWPORT_MARGIN_PX,
                    vp_w - TOUR_CARD_W_PX - TOUR_VIEWPORT_MARGIN_PX,
                )
            };
            let y = clamp(
                cy - TOUR_CARD_H_PX * 0.5,
                TOUR_VIEWPORT_MARGIN_PX,
                vp_h - TOUR_CARD_H_PX - TOUR_VIEWPORT_MARGIN_PX,
            );
            CardLayout {
                x,
                y,
                arrow: if side == TourPlacement::Right {
                    ArrowSide::Left
                } else {
                    ArrowSide::Right
                },
                arrow_offset: clamp(
                    cy - y,
                    TOUR_ARROW_MIN_OFFSET_PX,
                    TOUR_CARD_H_PX - TOUR_ARROW_MIN_OFFSET_PX,
                ),
            }
        }
    }
}

impl Shell {
    pub(super) fn maybe_start_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::harness::var(ENV_NO_GUIDE).is_some()
            || crate::harness::var(ENV_PRESELECT).is_some()
        {
            return;
        }
        let current = env!("CARGO_PKG_VERSION");
        match decide_startup_guide(
            current,
            self.onboarding_done,
            self.last_seen_version.as_deref(),
        ) {
            StartupGuide::Tour => {
                self.start_tour(0, cx);
            }
            StartupGuide::WhatsNew => {
                self.open_whats_new(window, cx);
            }
            StartupGuide::None => {}
        }
    }

    pub(super) fn show_tour(&mut self, _: &ShowTour, _window: &mut Window, cx: &mut Context<Self>) {
        self.start_tour(0, cx);
    }

    pub(super) fn show_whats_new(
        &mut self,
        _: &ShowWhatsNew,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_whats_new(window, cx);
    }

    fn start_tour(&mut self, step: usize, cx: &mut Context<Self>) {
        let guide = product_guide();
        if guide.tour.is_empty() {
            return;
        }
        let idx = step.min(guide.tour.len().saturating_sub(1));
        let target = guide.tour[idx].target;
        self.tour_bounds.borrow_mut().active_target = Some(target);
        self.ensure_tour_target(target, cx);
        self.tour_step = Some(idx);
        cx.notify();
    }

    fn ensure_tour_target(&mut self, target: TourTarget, cx: &mut Context<Self>) {
        match target {
            TourTarget::Sidebar => {
                self.sidebar_open = true;
                self.pane = Pane::Schema;
            }
            TourTarget::Inspector => {
                self.inspector_open = true;
                self.with_diagram(cx, |d| {
                    if d.selected().is_none()
                        && d.selected_enum().is_none()
                        && d.selected_ref().is_none()
                        && let Some(first) = d.schema().tables.first()
                    {
                        let qname = first.qualified_name();
                        d.select(&qname);
                    }
                });
            }
            TourTarget::Minimap => {
                self.with_diagram(cx, |d| {
                    d.minimap_open = Some(true);
                });
            }
            TourTarget::ViewSwitcher
            | TourTarget::ToolsIsland
            | TourTarget::Rail
            | TourTarget::Search
            | TourTarget::Zoom
            | TourTarget::Canvas
            | TourTarget::ExportBtn => {}
        }
    }

    fn finish_tour(&mut self, cx: &mut Context<Self>) {
        self.tour_step = None;
        self.tour_bounds.borrow_mut().active_target = None;
        self.onboarding_done = true;
        self.last_seen_version = Some(env!("CARGO_PKG_VERSION").to_string());
        self.save_prefs();
        cx.notify();
    }

    fn step_tour(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(cur) = self.tour_step else { return };
        let total = product_guide().tour.len();
        if total == 0 {
            self.finish_tour(cx);
            return;
        }
        let next = cur as isize + delta;
        if next < 0 {
            return;
        }
        if (next as usize) >= total {
            self.finish_tour(cx);
        } else {
            self.start_tour(next as usize, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ArrowSide, BoxRect, compute_card_layout};
    use crate::constants::TOUR_CARD_W_PX;
    use crate::guide::TourPlacement;

    #[test]
    fn card_centers_when_no_target() {
        let pos = compute_card_layout(None, TourPlacement::Bottom, 1200.0, 800.0);
        assert_eq!(pos.arrow, ArrowSide::None);
        assert!((pos.x - (1200.0 - TOUR_CARD_W_PX) * 0.5).abs() < 1.0);
    }

    #[test]
    fn card_flips_up_near_bottom_edge() {
        let r = BoxRect {
            x: 500.0,
            y: 720.0,
            w: 100.0,
            h: 40.0,
        };
        let pos = compute_card_layout(Some(r), TourPlacement::Bottom, 1200.0, 800.0);
        assert_eq!(pos.arrow, ArrowSide::Bottom);
        assert!(pos.y < r.y);
    }
}
