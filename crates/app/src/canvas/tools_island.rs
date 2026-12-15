//! Ilha de ferramentas encaixável: borda e orientação, alça de arrasto (prévia, zonas de
//! encaixe, `Esc`), estado recolhido e recolhimento automático por falta de espaço.
//! A geometria pura (borda mais próxima, recuos) fica em `crate::bars`.

use crate::actions::*;
use crate::bars::{
    ToolsDock, nearest_dock, tools_auto_collapse, tools_edge_offset, tools_effective_collapsed,
    tools_insets,
};
use crate::constants::{
    DIFF_PANEL_W_PX, ID_TOOLS_COLLAPSED, ID_TOOLS_GRIP, MIGRATION_PANEL_W_PX, TOOLS_BTN_PX,
    TOOLS_BTN_RADIUS_PX, TOOLS_COLLAPSED_GAP_PX, TOOLS_COLLAPSED_ICON_PX, TOOLS_DOCK_MARGIN_PX,
    TOOLS_DROP_ZONE_ACTIVE_ALPHA, TOOLS_DROP_ZONE_ALPHA, TOOLS_DROP_ZONE_PX, TOOLS_GRIP_CTX,
    TOOLS_GRIP_ICON_PX, TOOLS_GRIP_PX, TOOLS_PREVIEW_LEN_PX, TOOLS_PREVIEW_THICK_PX,
    TOOLS_TOP_BAR_CLEARANCE_PX,
};
use crate::glass::Glass;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Diagram, DiagramEvent, Tool};

/// Valor do arrasto da alça; também é a prévia (contorno) que segue o ponteiro.
#[derive(Clone)]
pub(super) struct ToolsGripDrag {
    horizontal: bool,
    accent: Hsla,
}

impl Render for ToolsGripDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = if self.horizontal {
            (TOOLS_PREVIEW_LEN_PX, TOOLS_PREVIEW_THICK_PX)
        } else {
            (TOOLS_PREVIEW_THICK_PX, TOOLS_PREVIEW_LEN_PX)
        };
        div()
            .w(px(w))
            .h(px(h))
            .rounded(px(TOOLS_DOCK_MARGIN_PX))
            .border_2()
            .border_color(self.accent)
            .bg(self.accent.opacity(TOOLS_DROP_ZONE_ALPHA))
    }
}

/// Estado efetivo da ilha neste quadro.
#[derive(Clone, Copy)]
pub(super) struct ToolsView {
    pub dock: ToolsDock,
    pub collapsed: bool,
    pub horizontal: bool,
    insets: (f32, f32),
    /// Distância até a borda (à direita, desvia do painel do modo Comparar).
    edge: f32,
}

impl Diagram {
    /// O shell repassa a preferência (borda, recolhida) a cada quadro.
    pub fn set_tools_layout(&mut self, layout: (ToolsDock, bool), cx: &mut Context<Self>) {
        if self.tools_layout != layout {
            // nova escolha explícita: a abertura temporária deixa de valer
            self.tools_peek = false;
            self.tools_layout = layout;
            cx.notify();
        }
    }

    pub(super) fn tools_view(&self) -> ToolsView {
        let (dock, pref_collapsed) = self.tools_layout;
        let minimap_visible = self.minimap_open && self.minimap_has_cards();
        let diff_w = self.diff_panel_width();
        let insets = tools_insets(dock, minimap_visible, diff_w);
        ToolsView {
            dock,
            collapsed: tools_effective_collapsed(
                pref_collapsed,
                self.tools_no_room(),
                self.tools_peek,
            ),
            horizontal: dock.is_horizontal(),
            insets,
            edge: tools_edge_offset(dock, diff_w),
        }
    }

    /// Largura do painel do modo Comparar (canto superior direito), quando aberto.
    fn diff_panel_width(&self) -> Option<f32> {
        self.diff.as_ref().map(|d| {
            if d.migration.is_some() {
                MIGRATION_PANEL_W_PX
            } else {
                DIFF_PANEL_W_PX
            }
        })
    }

    /// A ilha expandida não cabe na borda atual (recolhimento automático).
    fn tools_no_room(&self) -> bool {
        let dock = self.tools_layout.0;
        let minimap_visible = self.minimap_open && self.minimap_has_cards();
        let insets = tools_insets(dock, minimap_visible, self.diff_panel_width());
        let size = (f32::from(self.size.width), f32::from(self.size.height));
        // tamanho ainda desconhecido (primeiro quadro): não recolhe por engano
        size.0 > 0. && tools_auto_collapse(dock, size, insets)
    }

    /// Estado para o shell decidir o recolher/expandir: (sem espaço, aberta assim mesmo).
    pub fn tools_space_state(&self) -> (bool, bool) {
        (self.tools_no_room(), self.tools_peek)
    }

    /// Aplica o resultado de recolher/expandir já decidido pelo shell (preferência e abertura
    /// temporária juntas, para o próximo quadro não zerar a abertura).
    pub fn apply_tools_toggle(&mut self, layout: (ToolsDock, bool), peek: bool) {
        self.tools_layout = layout;
        self.tools_peek = peek;
    }

    /// Alça no início da ilha: arrastar encaixa na borda mais próxima, duplo clique recolhe;
    /// focada, `Shift+Setas` trocam a borda, `Enter` recolhe e `Esc` cancela o arrasto.
    pub(super) fn tools_grip(
        &self,
        g: &Glass,
        view: ToolsView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip = crate::i18n::t("Mover ferramentas: arraste, Shift+Setas; duplo clique recolhe");
        let (w, h) = if view.horizontal {
            (TOOLS_GRIP_PX, TOOLS_BTN_PX)
        } else {
            (TOOLS_BTN_PX, TOOLS_GRIP_PX)
        };
        let drag = ToolsGripDrag {
            horizontal: view.horizontal,
            accent: g.accent,
        };
        div()
            .id(ID_TOOLS_GRIP)
            .key_context(TOOLS_GRIP_CTX)
            .track_focus(&self.tools_grip_focus)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(tip)
            .w(px(w))
            .h(px(h))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(TOOLS_BTN_RADIUS_PX))
            .cursor(CursorStyle::OpenHand)
            .text_color(g.text_faint)
            .hover({
                let (h, t) = (g.hover, g.text);
                move |s| s.bg(h).text_color(t)
            })
            .focus({
                let (h, t) = (g.hover, g.text);
                move |s| s.bg(h).text_color(t)
            })
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.tools_grip_focus, cx);
                }),
            )
            .on_click(|ev, window, cx| {
                if ev.click_count() >= 2 {
                    window.dispatch_action(Box::new(ToggleToolsCollapsed), cx);
                }
            })
            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .on_action(cx.listener(|this, _: &CancelToolsDrag, window, cx| {
                if this.tools_drag.take().is_some() {
                    cx.stop_active_drag(window);
                    cx.notify();
                } else {
                    // sem arrasto, `Esc` devolve o foco ao canvas
                    window.focus(&this.focus, cx);
                }
            }))
            .child(
                Icon::new(if view.horizontal {
                    IconName::GripVertical
                } else {
                    IconName::GripHorizontal
                })
                .size(px(TOOLS_GRIP_ICON_PX)),
            )
            .into_any_element()
    }

    /// Ilha recolhida: ícone da ferramenta ativa e chevron apontando para dentro do canvas.
    pub(super) fn tools_collapsed_button(&self, g: &Glass, view: ToolsView) -> AnyElement {
        let tip = crate::i18n::t("Expandir ferramentas");
        let tool_icon = if self.tool == Tool::Hand {
            IconName::Hand
        } else {
            IconName::MousePointer2
        };
        let chevron = match view.dock {
            ToolsDock::Left => IconName::ChevronRight,
            ToolsDock::Right => IconName::ChevronLeft,
            ToolsDock::Top => IconName::ChevronDown,
            ToolsDock::Bottom => IconName::ChevronUp,
        };
        div()
            .id(ID_TOOLS_COLLAPSED)
            // mesmo foco da alça: recolher pelo teclado deixa o foco aqui; `Enter` expande
            .key_context(TOOLS_GRIP_CTX)
            .track_focus(&self.tools_grip_focus)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(tip)
            .flex()
            .when(!view.horizontal, Styled::flex_col)
            .items_center()
            .justify_center()
            .gap(px(TOOLS_COLLAPSED_GAP_PX))
            .min_w(px(TOOLS_BTN_PX))
            .min_h(px(TOOLS_BTN_PX))
            .rounded(px(TOOLS_BTN_RADIUS_PX))
            .text_color(g.accent)
            .hover({
                let h = g.hover;
                move |s| s.bg(h)
            })
            .focus({
                let h = g.hover;
                move |s| s.bg(h)
            })
            .tooltip(move |window, cx| {
                Tooltip::new(tip)
                    .action(&ToggleToolsCollapsed, Some(crate::actions::CTX))
                    .build(window, cx)
            })
            // o shell decide: sem espaço abre temporariamente; recolhida pela preferência expande
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(ToggleToolsCollapsed), cx);
            })
            .child(Icon::new(tool_icon).size(px(TOOLS_COLLAPSED_ICON_PX)))
            .child(
                Icon::new(chevron)
                    .size(px(TOOLS_GRIP_ICON_PX))
                    .text_color(g.text_faint),
            )
            .into_any_element()
    }

    /// Posiciona a ilha na borda: centralizada no espaço livre do eixo; no topo, abaixo da
    /// barra do Modo Foco / sala ao vivo quando visível.
    pub(super) fn dock_tools_island(&self, view: ToolsView, island: AnyElement) -> AnyElement {
        let m = TOOLS_DOCK_MARGIN_PX;
        let (start, end) = view.insets;
        let edge = view.edge;
        let top_bar = self.focus_mode() || self.collab_active;
        let wrap = div().absolute().flex();
        match view.dock {
            ToolsDock::Left => wrap
                .left(px(edge))
                .top(px(start))
                .bottom(px(end))
                .flex_col(),
            ToolsDock::Right => wrap
                .right(px(edge))
                .top(px(start))
                .bottom(px(end))
                .flex_col(),
            ToolsDock::Top => wrap
                .top(px(if top_bar {
                    m + TOOLS_TOP_BAR_CLEARANCE_PX
                } else {
                    m
                }))
                .left(px(start))
                .right(px(end)),
            ToolsDock::Bottom => wrap.bottom(px(edge)).left(px(start)).right(px(end)),
        }
        .justify_center()
        .items_start()
        .when(view.dock == ToolsDock::Right, Styled::items_end)
        .child(island)
        .into_any_element()
    }

    /// Zonas de encaixe destacadas durante o arrasto (a da borda alvo mais forte).
    pub(super) fn tools_drop_zones(&self, g: &Glass) -> Option<AnyElement> {
        let target = self.tools_drag?;
        let zone = |dock: ToolsDock| {
            let alpha = if dock == target {
                TOOLS_DROP_ZONE_ACTIVE_ALPHA
            } else {
                TOOLS_DROP_ZONE_ALPHA
            };
            let z = div().absolute().bg(g.accent.opacity(alpha));
            match dock {
                ToolsDock::Left => z.left_0().top_0().bottom_0().w(px(TOOLS_DROP_ZONE_PX)),
                ToolsDock::Right => z.right_0().top_0().bottom_0().w(px(TOOLS_DROP_ZONE_PX)),
                ToolsDock::Top => z.top_0().left_0().right_0().h(px(TOOLS_DROP_ZONE_PX)),
                ToolsDock::Bottom => z.bottom_0().left_0().right_0().h(px(TOOLS_DROP_ZONE_PX)),
            }
        };
        Some(
            div()
                .absolute()
                .size_full()
                .children(ToolsDock::ALL.map(zone))
                .into_any_element(),
        )
    }

    /// Movimento do arrasto da alça (coordenadas da janela; `bounds` = canvas).
    pub(super) fn tools_drag_move(
        &mut self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let local = (
            f32::from(position.x - bounds.origin.x),
            f32::from(position.y - bounds.origin.y),
        );
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let target = nearest_dock(local, size, self.tools_layout.0);
        if self.tools_drag != Some(target) {
            self.tools_drag = Some(target);
            cx.notify();
        }
    }

    /// Soltou o ponteiro: encaixa na borda prévia (o shell salva a preferência).
    pub(super) fn tools_drag_end(&mut self, cx: &mut Context<Self>) {
        if let Some(dock) = self.tools_drag.take() {
            cx.emit(DiagramEvent::DockTools(dock));
            cx.notify();
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
impl Diagram {
    pub fn tools_layout_for_test(&self) -> (ToolsDock, bool) {
        self.tools_layout
    }

    pub fn tools_grip_focus_for_test(&self) -> FocusHandle {
        self.tools_grip_focus.clone()
    }
}
