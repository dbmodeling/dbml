//! Barra de atividades (rail): à esquerda por padrão ou à direita (layout espelhado).

use super::menus::export_dropdown;
use super::*;
use crate::bars::{RailButton, RailSlot};
use crate::constants::{
    ID_RAIL_CONNECT, ID_RAIL_EDITOR, ID_RAIL_EXPORT_CODE, ID_RAIL_EXPORT_DBML,
    ID_RAIL_EXPORT_IMAGE, ID_RAIL_FILES, ID_RAIL_IMPORT, ID_RAIL_PALETTE, ID_RAIL_PROBLEMS,
    ID_RAIL_SCHEMA, ID_RAIL_SHORTCUTS, ID_RAIL_THEME, RAIL_ACTIVE_BAR_H_PX, RAIL_ACTIVE_BAR_TOP_PX,
    RAIL_ACTIVE_BAR_W_PX, RAIL_BTN_PX, RAIL_BTN_RADIUS_PX, RAIL_DIVIDER_H_PX, RAIL_DIVIDER_MY_PX,
    RAIL_DIVIDER_W_PX, RAIL_ICON_PX,
};

impl Shell {
    /// Barra de atividades, como no VS Code / GitHub Desktop. Os botões seguem
    /// `BarsLayout::rail_slots` (ordem fixa, ocultos filtrados); Aparência e Paleta nunca somem.
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI rail builder; splitting obscures navigation hierarchy."
    )]
    pub(in crate::shell) fn rail(&self, g: &Glass, cx: &mut Context<Self>) -> Stateful<Div> {
        let errors = self.doc().map_or(0, |d| d.counts().0);
        let right = self.bars.rail_side.is_right();
        // wrapper do tamanho do rail: a barrinha de ativo encosta na borda externa
        let slot = |on: bool| {
            div()
                .relative()
                .w_full()
                .h(px(RAIL_BTN_PX))
                .flex()
                .justify_center()
                .when(on, |d| {
                    d.child(
                        div()
                            .absolute()
                            .when(right, Styled::right_0)
                            .when(!right, Styled::left_0)
                            .top(px(RAIL_ACTIVE_BAR_TOP_PX))
                            .w(px(RAIL_ACTIVE_BAR_W_PX))
                            .h(px(RAIL_ACTIVE_BAR_H_PX))
                            .rounded(px(RAIL_ACTIVE_BAR_W_PX))
                            .bg(g.accent),
                    )
                })
        };
        let item = |id: &'static str,
                    icon: IconName,
                    tip: &'static str,
                    action: Box<dyn Action>,
                    is_active: bool,
                    badge: usize| {
            let on = is_active;
            let tip_action = action.boxed_clone();
            slot(on).child(
                div()
                    .id(id)
                    .role(Role::Tab)
                    .aria_label(tip)
                    .relative()
                    .size(px(RAIL_BTN_PX))
                    .rounded(px(RAIL_BTN_RADIUS_PX))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(if on { g.text } else { g.text_faint })
                    .when(on, |d| d.bg(g.hover))
                    .hover({
                        let (h, t) = (g.hover, g.text);
                        move |s| s.bg(h).text_color(t)
                    })
                    .active({
                        let a = g.active;
                        move |s| s.bg(a)
                    })
                    .tooltip(move |window, cx| {
                        Tooltip::new(tip)
                            .action(tip_action.as_ref(), Some(actions::CTX))
                            .build(window, cx)
                    })
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(action.boxed_clone(), cx);
                    })
                    .child(Icon::new(icon).size(px(RAIL_ICON_PX)))
                    .when(badge > 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .right(px(2.))
                                .min_w(px(14.))
                                .h(px(14.))
                                .px(px(3.))
                                .rounded_full()
                                .bg(g.danger)
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family(FONT_MONO)
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui_kit::white())
                                .child(badge.to_string()),
                        )
                    }),
            )
        };
        let t = crate::i18n::t;
        let pane_on = |pane: Pane| self.sidebar_open && !self.editor_open && self.pane == pane;
        // menus de exportação abrem para dentro da janela
        let export_anchor = if right {
            Anchor::TopRight
        } else {
            Anchor::TopLeft
        };
        let export = |id: &'static str, icon: IconName, tip: &'static str, group: &'static str| {
            slot(false).child(export_dropdown(
                g,
                &self.focus,
                id,
                icon,
                tip,
                group,
                self.export_sql_records,
                export_anchor,
            ))
        };
        let theme_icon = if self.mode == Mode::Dark {
            IconName::Moon
        } else {
            IconName::Sun
        };
        let mut rail = div()
            .id("rail")
            .role(Role::TabList)
            .aria_label(t("Barra de atividades"))
            .relative()
            .w(RAIL_W)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .py(px(8.))
            .bg(g.rail)
            .when(right, Styled::border_l_1)
            .when(!right, Styled::border_r_1)
            .border_color(g.edge_soft);
        let mut connections_inserted = false;
        for s in self.bars.rail_slots() {
            let is_problems = matches!(s, RailSlot::Button(RailButton::Problems));
            let el: AnyElement = match s {
                RailSlot::Button(b) => match b {
                    RailButton::Files => item(
                        ID_RAIL_FILES,
                        IconName::Folder,
                        t(b.label()),
                        Box::new(ShowFiles),
                        pane_on(Pane::Files),
                        0,
                    )
                    .into_any_element(),
                    RailButton::Schema => item(
                        ID_RAIL_SCHEMA,
                        IconName::Table2,
                        t(b.label()),
                        Box::new(ShowSchema),
                        pane_on(Pane::Schema),
                        0,
                    )
                    .into_any_element(),
                    RailButton::Problems => item(
                        ID_RAIL_PROBLEMS,
                        IconName::TriangleAlert,
                        t(b.label()),
                        Box::new(ShowProblems),
                        pane_on(Pane::Problems),
                        errors,
                    )
                    .into_any_element(),
                    RailButton::Editor => item(
                        ID_RAIL_EDITOR,
                        IconName::Braces,
                        t(b.label()),
                        Box::new(ToggleEditor),
                        self.editor_open,
                        0,
                    )
                    .into_any_element(),
                    RailButton::Connect => item(
                        ID_RAIL_CONNECT,
                        IconName::Database,
                        t(b.label()),
                        Box::new(ConnectDatabase),
                        false,
                        0,
                    )
                    .into_any_element(),
                    RailButton::Import => item(
                        ID_RAIL_IMPORT,
                        IconName::FileInput,
                        t(b.label()),
                        Box::new(ImportSqlDdl),
                        false,
                        0,
                    )
                    .into_any_element(),
                    RailButton::ExportDbml => item(
                        ID_RAIL_EXPORT_DBML,
                        IconName::FileDown,
                        t(b.label()),
                        Box::new(SaveFile),
                        false,
                        0,
                    )
                    .child(crate::shell::guide_ui::track_tour_anchor(
                        crate::guide::TourTarget::ExportBtn,
                        self.tour_bounds.clone(),
                    ))
                    .into_any_element(),
                    RailButton::ExportCode => export(
                        ID_RAIL_EXPORT_CODE,
                        IconName::DatabaseZap,
                        t("Exportar código (SQL / Mermaid)…"),
                        actions::GROUP_EXPORT_CODE,
                    )
                    .into_any_element(),
                    RailButton::ExportImage => export(
                        ID_RAIL_EXPORT_IMAGE,
                        IconName::ImageDown,
                        t("Exportar imagem (PNG / JPEG / SVG)…"),
                        actions::GROUP_EXPORT_IMAGE,
                    )
                    .into_any_element(),
                    RailButton::Agent => item(
                        crate::constants::ID_ACP_RAIL_BTN,
                        IconName::WandSparkles,
                        t(b.label()),
                        Box::new(ToggleAgentPanel),
                        self.agent_open,
                        0,
                    )
                    .into_any_element(),
                    RailButton::Theme => item(
                        ID_RAIL_THEME,
                        theme_icon,
                        t(b.label()),
                        Box::new(ToggleTheme),
                        false,
                        0,
                    )
                    .into_any_element(),
                    RailButton::Shortcuts => item(
                        ID_RAIL_SHORTCUTS,
                        IconName::Keyboard,
                        t(b.label()),
                        Box::new(ShowShortcuts),
                        false,
                        0,
                    )
                    .into_any_element(),
                },
                RailSlot::ExportDivider => div()
                    .flex_none()
                    .w(px(RAIL_DIVIDER_W_PX))
                    .h(px(RAIL_DIVIDER_H_PX))
                    .my(px(RAIL_DIVIDER_MY_PX))
                    .bg(g.edge_soft)
                    .into_any_element(),
                RailSlot::Spacer => div().flex_1().into_any_element(),
                RailSlot::Appearance => self.appearance_popover(g, cx).into_any_element(),
                RailSlot::Palette => item(
                    ID_RAIL_PALETTE,
                    IconName::Command,
                    t("Paleta de comandos"),
                    Box::new(OpenPalette),
                    false,
                    0,
                )
                .into_any_element(),
            };
            rail = rail.child(el);
            if is_problems {
                connections_inserted = true;
                rail = rail.child(item(
                    crate::constants::ID_RAIL_CONNECTIONS,
                    IconName::PlugZap,
                    crate::i18n::t("Conexões"),
                    Box::new(ShowConnections),
                    pane_on(Pane::Connections),
                    0,
                ));
            }
        }
        // Exportar DBML oculto: o passo de exportação do tour aponta para o rail inteiro
        if !self.bars.is_visible(RailButton::ExportDbml) {
            rail = rail.child(crate::shell::guide_ui::track_tour_anchor(
                crate::guide::TourTarget::ExportBtn,
                self.tour_bounds.clone(),
            ));
        }
        if !connections_inserted {
            rail = rail.child(item(
                crate::constants::ID_RAIL_CONNECTIONS,
                IconName::PlugZap,
                crate::i18n::t("Conexões"),
                Box::new(ShowConnections),
                pane_on(Pane::Connections),
                0,
            ));
        }
        rail.child(crate::shell::guide_ui::track_tour_anchor(
            crate::guide::TourTarget::Rail,
            self.tour_bounds.clone(),
        ))
    }
}
