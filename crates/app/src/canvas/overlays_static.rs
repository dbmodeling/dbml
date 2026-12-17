//! Legenda, estado vazio e catálogo de botões da ilha de ferramentas do canvas.

use crate::actions::{self, *};
use crate::constants::{ID_TOOL_COLLAB, ID_TOOL_DIFF};
use crate::glass::{FONT_MONO, Glass, TEXT_SM, TEXT_XS};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::*;

use super::cards::badge;
use super::overlays::float;

/// Legenda acima da ilha de zoom (ou acima do minimapa quando visível).
pub(super) fn legend(g: &Glass, legend_progress: f32, minimap_visible: bool) -> AnyElement {
    let legend_bottom = crate::canvas_geom::legend_bottom_px(minimap_visible);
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
        .right(px(crate::canvas_geom::OVERLAY_RIGHT_PX))
        .w(px(crate::canvas_geom::LEGEND_W_PX))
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
        (
            ID_TOOL_COLLAB,
            IconName::PlugZap,
            crate::i18n::t("Modo Ao Vivo (E2EE)"),
            Box::new(ToggleCollabPopover),
            true,
        ),
    ]
}
