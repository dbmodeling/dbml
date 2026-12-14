//! Menu principal e popover de exportação da titlebar.

use super::*;

/// Menu principal: um submenu por grupo do catálogo (280px) e, no fim, paleta e atalhos.
pub(super) fn main_menu_items(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let groups = ["Arquivo", "Editar", "Exibir", "Canvas", "Tabelas"];
    let mut menu = menu.min_w(px(220.));
    for group in groups {
        menu = menu.submenu_with_icon(
            Some(Icon::new(group_icon(group))),
            crate::i18n::t(group),
            window,
            cx,
            move |m, _, _| {
                actions::catalog()
                    .into_iter()
                    .filter(|e| e.group == group)
                    .fold(m.min_w(px(280.)), |m, e| {
                        let ic = action_icon(e.action.as_ref(), group);
                        m.menu_with_icon(e.label, Icon::new(ic), e.action)
                    })
            },
        );
    }
    menu.separator()
        .menu_with_icon(
            crate::i18n::t("Paleta de comandos"),
            Icon::new(IconName::Command),
            Box::new(OpenPalette),
        )
        .menu_with_icon(
            crate::i18n::t("Atalhos de teclado"),
            Icon::new(IconName::Keyboard),
            Box::new(ShowShortcuts),
        )
        .menu_with_icon(
            crate::i18n::t("Tour guiado"),
            Icon::new(IconName::Info),
            Box::new(ShowTour),
        )
        .menu_with_icon(
            crate::i18n::t("O que há de novo"),
            Icon::new(IconName::WandSparkles),
            Box::new(ShowWhatsNew),
        )
        .menu_with_icon(
            crate::i18n::t("Verificar atualizações"),
            Icon::new(IconName::RefreshCw),
            Box::new(CheckForUpdates),
        )
}

/// Botão da titlebar que abre o popover de exportação (290px): título em caixa alta e uma linha
/// por formato, com selo da extensão (imagem: com descrição). As ações são as do catálogo.
#[expect(
    clippy::too_many_lines,
    reason = "Declarative GPUI menu builder; splitting obscures menu hierarchy."
)]
pub(super) fn export_dropdown(
    g: &Glass,
    focus: &FocusHandle,
    id: &'static str,
    icon: IconName,
    tip: &'static str,
    group: &'static str,
    sql_records: bool,
) -> Div {
    type ExportRow = (
        Box<dyn Action>,
        &'static str,
        &'static str,
        &'static str,
        IconName,
    );
    let code = group == actions::GROUP_EXPORT_CODE;
    let g = *g;
    // (ação, nome, descrição, extensão, ícone)
    let rows: Vec<ExportRow> = if code {
        let db = IconName::Database;
        vec![
            (Box::new(ExportSqlPostgres), "PostgreSQL", "", ".sql", db),
            (
                Box::new(ExportSqlMysql),
                "MySQL",
                "",
                ".sql",
                IconName::Database,
            ),
            (
                Box::new(ExportSqlSqlite),
                "SQLite",
                "",
                ".sql",
                IconName::Database,
            ),
            (
                Box::new(ExportSqlSqlServer),
                "SQL Server",
                "",
                ".sql",
                IconName::Database,
            ),
            (
                Box::new(ExportSqlOracle),
                "Oracle",
                "",
                ".sql",
                IconName::Database,
            ),
            (
                Box::new(ExportMermaid),
                "Mermaid erDiagram",
                "",
                ".mmd",
                IconName::GitFork,
            ),
        ]
    } else {
        vec![
            (
                Box::new(ExportPng),
                "PNG",
                crate::i18n::t("Raster · resolução 2×"),
                ".png",
                IconName::Image,
            ),
            (
                Box::new(ExportJpeg),
                "JPEG",
                crate::i18n::t("Raster · fundo sólido"),
                ".jpg",
                IconName::Image,
            ),
            (
                Box::new(ExportSvg),
                crate::i18n::t("SVG vetorial"),
                crate::i18n::t("Escalável, editável"),
                ".svg",
                IconName::PenTool,
            ),
        ]
    };
    let rows = std::rc::Rc::new(rows);
    div().flex_none().child(
        Button::new(id)
            .ghost()
            .small()
            .w(px(28.))
            .h(px(28.))
            .rounded(px(7.))
            .icon(Icon::new(icon).size(px(15.)).text_color(g.text_faint))
            .tooltip(tip)
            .map(|button| {
                motion::dropdown(
                    id,
                    button,
                    Anchor::TopRight,
                    focus.clone(),
                    move |menu, _, _| {
                        let mut menu = menu.min_w(px(290.)).label(if code {
                            crate::i18n::t("EXPORTAR CÓDIGO")
                        } else {
                            crate::i18n::t("EXPORTAR IMAGEM")
                        });
                        for (action, name, desc, ext, icon) in rows.iter() {
                            let (name, desc, ext, icon) = (*name, *desc, *ext, *icon);
                            menu = menu.menu_element(action.boxed_clone(), move |_, _| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .w_full()
                                    .min_h(if code { px(26.) } else { px(48.) })
                                    .py(if code { px(0.) } else { px(5.) })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_none()
                                            .size(if code { px(16.) } else { px(28.) })
                                            .items_center()
                                            .justify_center()
                                            .when(!code, |d| d.rounded(px(7.)).bg(g.input))
                                            .child(
                                                Icon::new(icon)
                                                    .size(px(15.))
                                                    .text_color(g.text_muted),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(TEXT_SM)
                                                    .line_height(px(18.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(crate::i18n::t(name)),
                                            )
                                            .when(!desc.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .line_height(px(15.))
                                                        .text_color(g.text_faint)
                                                        .child(crate::i18n::t(desc)),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_none()
                                            .items_center()
                                            .justify_center()
                                            .w(px(44.))
                                            .h(px(20.))
                                            .rounded(px(4.))
                                            .bg(g.input)
                                            .font_family(FONT_MONO)
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(g.text_muted)
                                            .child(ext),
                                    )
                            });
                        }
                        if code {
                            menu = menu.separator().menu_with_check(
                                crate::i18n::t("Incluir dados de exemplo (Records)"),
                                sql_records,
                                Box::new(ToggleSqlRecords),
                            );
                        }
                        menu
                    },
                )
            }),
    )
}
