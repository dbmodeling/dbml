//! Ilhas flutuantes do canvas: ferramentas, Modo Foco, zoom, legenda e estado vazio.

use crate::actions::{self, *};
use crate::constants::{
    COLLAB_MAX_VISIBLE_AVATARS, ID_COLLAB_BAR, ID_TOOL_COLLAB, ID_TOOL_DIFF, ID_TOOLS_ISLAND,
    TOOLS_BTN_PX,
};
use crate::glass::{FONT_MONO, Glass, TEXT_XS, elevation};
use crate::motion;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) use super::overlays_static::tool_items;
use super::overlays_static::{empty_state, legend};
use super::{Diagram, Tool};

impl Diagram {
    /// Ferramentas, zoom, legenda e estado de arquivo vazio.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI overlay builder; splitting obscures the layer hierarchy."
    )]
    pub(super) fn overlays(
        &self,
        g: &Glass,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let legend_progress = motion::value(
            "legend-motion",
            f32::from(self.legend_open),
            motion::BASE,
            window,
            cx,
        );
        // ilha de ferramentas: borda, alça ou botão recolhido e zonas de encaixe do arrasto
        let tools_view = self.tools_view();
        let tools_lead = if tools_view.collapsed {
            self.tools_collapsed_button(g, tools_view)
        } else {
            self.tools_grip(g, tools_view, cx)
        };
        let drop_zones = self.tools_drop_zones(g);
        // botão de ferramenta: a ativa ganha o fundo `sel`; desabilitado = esmaecido, sem clique
        let mut tool_btn = |id: &'static str,
                            icon: IconName,
                            tip: &'static str,
                            action: Box<dyn Action>,
                            on: bool,
                            enabled: bool,
                            side: f32| {
            let tip_action = action.boxed_clone();
            let active = motion::value(
                (ElementId::from(id), "active"),
                f32::from(on),
                motion::BASE,
                window,
                cx,
            );
            let hover = motion::value(
                (ElementId::from(id), "hover"),
                f32::from(enabled && self.hovered_tool == Some(id)),
                motion::FAST,
                window,
                cx,
            );
            let press = motion::value(
                (ElementId::from(id), "press"),
                f32::from(enabled && self.pressed_tool == Some(id)),
                motion::FAST,
                window,
                cx,
            );
            let active_background = if id == "tool-select" {
                g.accent
            } else {
                g.accent.opacity(0.16)
            };
            let active_color = if id == "tool-select" {
                gpui_kit::white()
            } else {
                g.accent
            };
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(tip)
                .size(px(side))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(motion::color(g.text_muted, active_color, active))
                .bg(motion::color(
                    g.hover.opacity(hover),
                    active_background,
                    active,
                ))
                .opacity(if enabled { 1. - 0.18 * press } else { 0.4 })
                .on_hover(cx.listener(move |this, over, _, cx| {
                    this.hovered_tool = if *over { Some(id) } else { None };
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.pressed_tool = Some(id);
                        cx.notify();
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.pressed_tool = None;
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.pressed_tool = None;
                        cx.notify();
                    }),
                )
                .tooltip(move |window, cx| {
                    Tooltip::new(tip)
                        .action(tip_action.as_ref(), Some(actions::CANVAS))
                        .build(window, cx)
                })
                .when(enabled, |d| {
                    d.on_click(move |_, window, cx| {
                        window.dispatch_action(action.boxed_clone(), cx);
                    })
                })
                .child(Icon::new(icon).size(px(16.)))
        };
        let hsep = || div().h(px(1.)).mx(px(4.)).my(px(3.)).bg(g.edge_soft);
        let vsep = || div().w(px(1.)).h(px(14.)).mx(px(2.)).bg(g.edge_soft);
        let mut out = Vec::new();

        // Ferramentas: encaixadas numa borda; vertical nas laterais, horizontal no topo e na base.
        out.extend(drop_zones);
        let n_sel = usize::from(self.selected.is_some()) + self.multi.len();
        let mut tools = island(ID_TOOLS_ISLAND, crate::i18n::t("Ferramentas"), g)
            .when(!tools_view.horizontal, Styled::flex_col)
            .child(tools_lead);
        if !tools_view.collapsed {
            for (id, icon, tip, action, sep) in tool_items() {
                let on = match id {
                    "tool-select" => self.tool == Tool::Select,
                    "tool-hand" => self.tool == Tool::Hand,
                    "tool-focus" => self.focus_mode(),
                    ID_TOOL_DIFF => self.diff_active(),
                    "tool-editor" => g.editor_open,
                    ID_TOOL_COLLAB => self.collab_active,
                    _ => false,
                };
                let enabled = match id {
                    "tool-group" => n_sel >= 2,
                    "tool-focus" => n_sel >= 1 || self.focus_mode,
                    _ => true,
                };
                tools = tools
                    .when(sep && tools_view.horizontal, |d| d.child(vsep()))
                    .when(sep && !tools_view.horizontal, |d| d.child(hsep()))
                    .child(tool_btn(id, icon, tip, action, on, enabled, TOOLS_BTN_PX));
            }
        }
        let tools = div()
            .relative()
            .child(tools)
            .when_some(self.tour_bounds.clone(), |d, map| {
                d.child(crate::shell::guide_ui::track_tour_anchor(
                    crate::guide::TourTarget::ToolsIsland,
                    map,
                ))
            })
            .into_any_element();
        out.push(self.dock_tools_island(tools_view, tools));
        if self.focus_mode() {
            out.push(self.focus_bar(g));
        }

        // Zoom, ajuste e legenda no canto inferior direito.
        let pct = format!("{}%", (self.zoom * 100.).round() as i32);
        out.push(
            div()
                .absolute()
                .bottom(px(12.))
                .right(px(12.))
                .when_some(self.tour_bounds.clone(), |d, map| {
                    d.child(crate::shell::guide_ui::track_tour_anchor(
                        crate::guide::TourTarget::Zoom,
                        map,
                    ))
                })
                .child(
                    island("canvas-zoom", "Zoom", g)
                        .font_family(FONT_MONO)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(TEXT_XS)
                        .child(tool_btn(
                            "zoom-out",
                            IconName::Minus,
                            crate::i18n::t("Diminuir zoom"),
                            Box::new(ZoomOut),
                            false,
                            true,
                            30.,
                        ))
                        .child(
                            div()
                                .id("zoom-pct")
                                .role(Role::Button)
                                .aria_label(crate::i18n::t("Restaurar zoom (100%)"))
                                .w(px(38.))
                                .flex()
                                .justify_center()
                                .text_color(g.text)
                                .tooltip(|window, cx| {
                                    Tooltip::new(crate::i18n::t("Restaurar zoom (100%)"))
                                        .action(&ResetZoom, Some(actions::CANVAS))
                                        .build(window, cx)
                                })
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ResetZoom), cx);
                                })
                                .child(pct),
                        )
                        .child(tool_btn(
                            "zoom-in",
                            IconName::Plus,
                            crate::i18n::t("Aumentar zoom"),
                            Box::new(ZoomIn),
                            false,
                            true,
                            30.,
                        ))
                        .child(vsep())
                        .child(tool_btn(
                            "zoom-fit",
                            IconName::Scan,
                            crate::i18n::t("Ajustar à tela"),
                            Box::new(FitView),
                            false,
                            true,
                            30.,
                        ))
                        .child(vsep())
                        .child(tool_btn(
                            "toggle-minimap",
                            IconName::Frame,
                            crate::i18n::t("Minimapa"),
                            Box::new(ToggleMinimap),
                            self.minimap_visible(),
                            self.minimap_has_cards(),
                            30.,
                        ))
                        .child(tool_btn(
                            "help-legend",
                            IconName::Info,
                            crate::i18n::t("Legenda"),
                            Box::new(ToggleLegend),
                            self.legend_open,
                            true,
                            30.,
                        )),
                )
                .into_any_element(),
        );

        let minimap_visible = self.minimap_visible();
        if minimap_visible && let Some(minimap) = self.minimap_overlay(g, cx) {
            out.push(minimap);
        }

        if legend_progress > 0. {
            out.push(legend(g, legend_progress, minimap_visible));
        }

        if self.collab_active {
            out.push(self.collab_live_bar(g, cx));
            self.push_remote_presence_overlays(&mut out);
        }

        if self.schema.tables.is_empty() && self.schema.enums.is_empty() {
            out.push(empty_state(g));
        }
        out
    }

    /// Barra superior flutuante do Modo Ao Vivo (avatares, contagem de peers, View-only, Follow Mode).
    fn collab_live_bar(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let visible = self.collab_peers.iter().take(COLLAB_MAX_VISIBLE_AVATARS);
        let overflow = self
            .collab_peers
            .len()
            .saturating_sub(COLLAB_MAX_VISIBLE_AVATARS);
        let role_label = if self.collab_viewer {
            "View-only"
        } else {
            "Live"
        };
        let count_label = format!("{}", self.collab_peers.len() + 1);

        let avatars: Vec<AnyElement> = visible
            .enumerate()
            .map(|(idx, peer)| {
                let initial = peer
                    .info
                    .display_name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string();
                let peer_id = peer.info.peer_id.clone();
                let is_following = self.following_peer_id.as_deref() == Some(peer_id.as_str());
                div()
                    .id(("collab-av", idx))
                    .size(px(22.))
                    .rounded_full()
                    .bg(g.accent)
                    .when(is_following, |d| {
                        d.border_2().border_color(gpui_kit::white())
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui_kit::white())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.following_peer_id =
                            if this.following_peer_id.as_deref() == Some(peer_id.as_str()) {
                                None
                            } else {
                                Some(peer_id.clone())
                            };
                        cx.notify();
                    }))
                    .child(initial)
                    .into_any_element()
            })
            .collect();

        div()
            .absolute()
            .top(px(12.))
            .left(relative(0.5))
            .ml(px(-110.))
            .child(
                island(ID_COLLAB_BAR, "Live Room", g)
                    .px(px(10.))
                    .py(px(4.))
                    .gap(px(8.))
                    .items_center()
                    .child(div().size(px(7.)).rounded_full().bg(g.ok))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child(role_label),
                    )
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .font_family(FONT_MONO)
                            .text_color(g.text_muted)
                            .child(count_label),
                    )
                    .when(self.collab_host_disconnected, |d| {
                        d.child(
                            div()
                                .text_size(TEXT_XS)
                                .text_color(g.warning)
                                .child("Host offline"),
                        )
                    })
                    .children(avatars)
                    .when(overflow > 0, |d| {
                        d.child(
                            div()
                                .text_size(TEXT_XS)
                                .font_family(FONT_MONO)
                                .text_color(g.text_muted)
                                .child(format!("+{overflow}")),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Desenha cursores remotos em coordenadas de mundo.
    fn push_remote_presence_overlays(&self, out: &mut Vec<AnyElement>) {
        for peer in &self.collab_peers {
            let Some(aw) = &peer.awareness else {
                continue;
            };
            if let Some(cursor) = aw.cursor
                && cursor.x.is_finite()
                && cursor.y.is_finite()
            {
                let sx = cursor.x as f32 * self.zoom + self.pan.0;
                let sy = cursor.y as f32 * self.zoom + self.pan.1;
                let label: String = peer.info.display_name.chars().take(18).collect();
                out.push(
                    div()
                        .absolute()
                        .left(px(sx))
                        .top(px(sy))
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(9.))
                        .bg(gpui_kit::rgb(0x589aed))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(gpui_kit::white())
                        .child(label)
                        .into_any_element(),
                );
            }
        }
    }

    /// Barra do Modo Foco (profundidade e saída), no topo ao centro.
    pub(super) fn focus_bar(&self, g: &Glass) -> AnyElement {
        let depth = self.focus_depth;
        let focus_bar = island("canvas-focus-bar", crate::i18n::t("Modo Foco"), g)
            .px(px(10.))
            .gap(px(8.))
            .child(
                div()
                    .text_size(TEXT_XS)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.accent)
                    .child(crate::i18n::t("Modo Foco")),
            )
            .child(
                div()
                    .id("focus-depth-pill")
                    .role(Role::Button)
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .bg(g.accent.opacity(0.16))
                    .text_size(TEXT_XS)
                    .font_family(FONT_MONO)
                    .text_color(g.accent)
                    .cursor_pointer()
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(CycleFocusDepth), cx);
                    })
                    .child(if depth == 1 { "1-hop" } else { "2-hop" }),
            )
            .child(
                div()
                    .id("focus-exit-btn")
                    .role(Role::Button)
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .text_size(TEXT_XS)
                    .text_color(g.text_muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ToggleFocusMode), cx);
                    })
                    .child("Esc"),
            );
        div()
            .absolute()
            .top(px(12.))
            .left(relative(0.5))
            .ml(px(-95.))
            .child(focus_bar)
            .into_any_element()
    }
}

/// Vidro flutuante: fundo `island`, contorno `edge_strong`, elevação.
pub(super) fn float(el: Stateful<Div>, g: &Glass) -> Stateful<Div> {
    el.rounded(px(12.))
        .border_1()
        .border_color(g.edge_soft)
        .bg(g.island)
        .shadow(elevation(g.mode))
        .occlude()
        // clique nas ilhas não inicia pan/seleção no fundo nem abre o menu de contexto
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
}

/// Ilha de botões (barra de ferramentas) sobre o vidro flutuante.
pub(super) fn island(id: &'static str, label: &'static str, g: &Glass) -> Stateful<Div> {
    float(div().id(id), g)
        .role(Role::Toolbar)
        .aria_label(label)
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(4.))
}
