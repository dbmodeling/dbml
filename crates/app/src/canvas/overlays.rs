//! Ilhas flutuantes do canvas: ferramentas, Modo Foco, zoom, legenda e estado vazio.

use crate::actions::{self, *};
use crate::constants::{ID_TOOL_DIFF, TOOL_ISLAND_OFFSET_Y_PX};
use crate::glass::{FONT_MONO, Glass, TEXT_SM, TEXT_XS, elevation};
use crate::motion;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::cards::badge;
use super::{Diagram, Tool};

impl Diagram {
    /// Ferramentas, zoom, legenda e estado de arquivo vazio.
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

        // Ferramentas à esquerda.
        let n_sel = usize::from(self.selected.is_some()) + self.multi.len();
        let mut tools = island("canvas-tools", crate::i18n::t("Ferramentas"), g).flex_col();
        for (id, icon, tip, action, sep) in tool_items() {
            let on = match id {
                "tool-select" => self.tool == Tool::Select,
                "tool-hand" => self.tool == Tool::Hand,
                "tool-focus" => self.focus_mode(),
                ID_TOOL_DIFF => self.diff_active(),
                "tool-editor" => g.editor_open,
                _ => false,
            };
            let enabled = match id {
                "tool-group" => n_sel >= 2,
                "tool-focus" => n_sel >= 1 || self.focus_mode,
                _ => true,
            };
            tools = tools
                .when(sep, |d| d.child(hsep()))
                .child(tool_btn(id, icon, tip, action, on, enabled, 32.));
        }
        out.push(
            div()
                .absolute()
                .left(px(12.))
                .top(relative(0.5))
                .mt(px(TOOL_ISLAND_OFFSET_Y_PX))
                .child(tools)
                .when_some(self.tour_bounds.clone(), |d, map| {
                    d.child(crate::shell::guide_ui::track_tour_anchor(
                        crate::guide::TourTarget::TopbarAdd,
                        map,
                    ))
                })
                .into_any_element(),
        );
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
                            self.minimap_open && self.minimap_has_cards(),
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

        let minimap_visible = self.minimap_open && self.minimap_has_cards();
        if minimap_visible && let Some(minimap) = self.minimap_overlay(g, cx) {
            out.push(minimap);
        }

        if legend_progress > 0. {
            out.push(legend(g, legend_progress, minimap_visible));
        }

        if self.schema.tables.is_empty() && self.schema.enums.is_empty() {
            out.push(empty_state(g));
        }
        out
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

/// Legenda acima da ilha de zoom (ou acima do minimapa quando visível).
pub(super) fn legend(g: &Glass, legend_progress: f32, minimap_visible: bool) -> AnyElement {
    let legend_bottom = if minimap_visible { 202. } else { 56. };
    let row = |swatch: AnyElement, text: &'static str| {
        div()
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_color(g.text_muted)
            .child(
                div()
                    .w(px(30.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .child(swatch),
            )
            .child(text)
    };
    let bar = |h: f32, c: Hsla| {
        div()
            .w(px(26.))
            .h(px(h))
            .rounded(px(2.))
            .bg(c)
            .into_any_element()
    };
    float(div().id("canvas-legend"), g)
        .absolute()
        .bottom(px(legend_bottom - 6. * (1. - legend_progress)))
        .opacity(legend_progress)
        .right(px(12.))
        .w(px(256.))
        .p(px(6.))
        .bg(g.modal)
        .flex()
        .flex_col()
        .text_size(px(12.5))
        .child(
            div()
                .h(px(30.))
                .pl(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(TEXT_XS)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(g.text)
                .child(crate::i18n::t("LEGENDA"))
                .child(
                    Button::new("legend-close")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .tooltip_with_action(
                            crate::i18n::t("Ocultar legenda"),
                            &ToggleLegend,
                            Some(actions::CTX),
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ToggleLegend), cx);
                        }),
                ),
        )
        .child(row(
            Icon::new(IconName::KeyRound)
                .size(px(12.))
                .text_color(g.accent)
                .into_any_element(),
            crate::i18n::t("Chave primária"),
        ))
        .child(row(
            Icon::new(IconName::Link)
                .size(px(12.))
                .text_color(g.link)
                .into_any_element(),
            crate::i18n::t("Chave estrangeira"),
        ))
        .child(row(
            badge("NN", gpui_kit::transparent_black(), g.text_faint, 1.).into_any_element(),
            crate::i18n::t("Não nulo · UQ único"),
        ))
        .child(row(
            bar(1.5, g.rel_line),
            crate::i18n::t("Relação (coluna → coluna)"),
        ))
        .child(row(
            badge("N·1", gpui_kit::transparent_black(), g.text_muted, 1.).into_any_element(),
            crate::i18n::t("Cardinalidade: muitos · um"),
        ))
        .child(row(
            bar(2.5, g.accent),
            crate::i18n::t("Tabela selecionada e suas relações"),
        ))
        .into_any_element()
}

/// Ações para começar um arquivo vazio.
pub(super) fn empty_state(g: &Glass) -> AnyElement {
    let action_btn = |id: &'static str,
                      icon: IconName,
                      label: &'static str,
                      keys: &'static str,
                      action: Box<dyn Action>| {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .h(px(34.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .text_size(TEXT_SM)
            .text_color(g.text)
            .hover({
                let h = g.hover;
                move |st| st.bg(h)
            })
            .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            .child(Icon::new(icon).size(px(16.)).text_color(g.accent))
            .child(div().flex_1().child(label))
            .child(
                div()
                    .font_family(FONT_MONO)
                    .text_size(px(11.))
                    .text_color(g.text_faint)
                    .child(keys),
            )
    };
    div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("canvas-empty")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .w(px(300.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .text_left()
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(g.text)
                        .child(crate::i18n::t("Nenhuma tabela ainda")),
                )
                .child(
                    div()
                        .text_size(TEXT_SM)
                        .line_height(relative(1.5))
                        .text_color(g.text_muted)
                        .child(crate::i18n::t(
                            "Escreva seu esquema DBML no editor ou abra um arquivo existente.",
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .mt(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .text_left()
                        .child(action_btn(
                            "empty-editor",
                            IconName::Braces,
                            crate::i18n::t("Abrir editor DBML"),
                            "Ctrl E",
                            Box::new(ToggleEditor),
                        ))
                        .child(action_btn(
                            "empty-open",
                            IconName::FolderOpen,
                            crate::i18n::t("Abrir arquivo"),
                            "Ctrl O",
                            Box::new(OpenFile),
                        ))
                        .child(action_btn(
                            "empty-import",
                            IconName::FileInput,
                            crate::i18n::t("Importar SQL DDL"),
                            "",
                            Box::new(ImportSqlDdl),
                        ))
                        .child(action_btn(
                            "empty-connect",
                            IconName::Database,
                            crate::i18n::t("Conectar ao banco"),
                            "",
                            Box::new(ConnectDatabase),
                        )),
                ),
        )
        .into_any_element()
}

/// Botão da ilha de ferramentas: (id, ícone, dica, ação, divisor antes).
pub(super) type ToolItem = (&'static str, IconName, &'static str, Box<dyn Action>, bool);

/// Ilha de ferramentas na ordem do protótipo v5.
pub(super) fn tool_items() -> Vec<ToolItem> {
    vec![
        (
            "tool-select",
            IconName::MousePointer2,
            crate::i18n::t("Selecionar"),
            Box::new(ToolSelect),
            false,
        ),
        (
            "tool-hand",
            IconName::Hand,
            crate::i18n::t("Mão: mover a vista"),
            Box::new(ToolHand),
            false,
        ),
        (
            "tool-table",
            IconName::SquarePlus,
            crate::i18n::t("Nova tabela"),
            Box::new(NewTable),
            true,
        ),
        (
            "tool-enum",
            IconName::ListPlus,
            crate::i18n::t("Novo enum"),
            Box::new(NewEnum),
            false,
        ),
        (
            "tool-group",
            IconName::Group,
            crate::i18n::t("Agrupar seleção"),
            Box::new(GroupSelection),
            false,
        ),
        (
            "tool-layout",
            IconName::LayoutGrid,
            "Auto-layout",
            Box::new(Relayout),
            true,
        ),
        (
            "tool-focus",
            IconName::Scan,
            crate::i18n::t("Modo Foco (vizinhança FK)"),
            Box::new(ToggleFocusMode),
            false,
        ),
        (
            ID_TOOL_DIFF,
            IconName::GitCompare,
            crate::i18n::t("Comparar com HEAD (git)"),
            Box::new(ToggleDiffMode),
            false,
        ),
        (
            "tool-editor",
            IconName::Braces,
            "Editor DBML",
            Box::new(ToggleEditor),
            false,
        ),
    ]
}
