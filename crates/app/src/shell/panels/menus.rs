//! Menu principal (com Exibir → Aparência) e popover de exportação do rail.

use super::*;
use crate::bars::{BarsLayout, RailButton};

/// Menu principal: um submenu por grupo do catálogo (280px) e, no fim, paleta e atalhos.
/// `bars` é o estado atual da disposição das barras (marcas do submenu Exibir → Aparência);
/// o menu é reconstruído a cada abertura, então reabre já refletindo a mudança.
pub(super) fn main_menu_items(
    bars: BarsLayout,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, window, cx| main_menu(menu, &bars, window, cx)
}

fn main_menu(
    menu: PopupMenu,
    bars: &BarsLayout,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let groups = ["Arquivo", "Editar", "Exibir", "Canvas", "Tabelas"];
    let mut menu = menu.min_w(px(220.));
    for group in groups {
        let bars = bars.clone();
        menu = menu.submenu_with_icon(
            Some(Icon::new(group_icon(group))),
            crate::i18n::t(group),
            window,
            cx,
            move |m, window, cx| {
                let m = m.min_w(px(280.));
                // Exibir abre com o submenu Aparência no topo, como no VS Code
                let m = if group == crate::constants::GROUP_VIEW {
                    appearance_menu(m, &bars, window, cx).separator()
                } else {
                    m
                };
                actions::catalog()
                    .into_iter()
                    .filter(|e| e.group == group && !actions::is_bars_action(e.action.as_ref()))
                    .fold(m, |m, e| {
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
            crate::i18n::t("Ver exemplo"),
            Icon::new(IconName::FileCode),
            Box::new(OpenSample),
        )
        .menu_with_icon(
            crate::i18n::t("Reportar problema"),
            Icon::new(IconName::TriangleAlert),
            Box::new(ReportIssue),
        )
        .menu_with_icon(
            crate::i18n::t("Verificar atualizações"),
            Icon::new(IconName::RefreshCw),
            Box::new(CheckForUpdates),
        )
}

/// Exibir → Aparência: lado do rail, borda e recolhimento da ilha, botões visíveis do rail e
/// restauração do padrão. Cada item é uma ação do catálogo (também na paleta).
fn appearance_menu(
    menu: PopupMenu,
    bars: &BarsLayout,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let bars = bars.clone();
    menu.submenu_with_icon(
        Some(Icon::new(IconName::Palette)),
        crate::i18n::t("Aparência"),
        window,
        cx,
        move |m, window, cx| {
            let t = crate::i18n::t;
            let side = bars.rail_side;
            let dock = bars.tools_dock;
            let shown = bars.clone();
            m.min_w(px(crate::constants::APPEARANCE_MENU_W_PX))
                .submenu(
                    t("Posição da barra de atividades"),
                    window,
                    cx,
                    move |m, _, _| {
                        actions::RAIL_SIDE_COMMANDS.iter().fold(m, |m, &(s, _)| {
                            m.menu_with_check(t(s.label()), s == side, Box::new(MoveRail(s)))
                        })
                    },
                )
                .submenu(
                    t("Posição das ferramentas"),
                    window,
                    cx,
                    move |m, _, _| {
                        actions::TOOLS_DOCK_COMMANDS.iter().fold(m, |m, &(d, _)| {
                            m.menu_with_check(t(d.label()), d == dock, Box::new(MoveTools(d)))
                        })
                    },
                )
                .menu_with_check(
                    t("Recolher ferramentas"),
                    bars.tools_collapsed,
                    Box::new(ToggleToolsCollapsed),
                )
                .separator()
                .submenu(
                    t("Botões da barra de atividades"),
                    window,
                    cx,
                    move |m, _, _| {
                        RailButton::ALL
                            .iter()
                            .fold(
                                m.min_w(px(crate::constants::RAIL_BUTTONS_MENU_W_PX)),
                                |m, &b| {
                                    m.menu_with_check(
                                        t(b.label()),
                                        shown.is_visible(b),
                                        Box::new(ToggleRailButton(b)),
                                    )
                                },
                            )
                            .separator()
                            // caminho de volta: nunca ocultáveis
                            .menu_with_check_and_disabled(
                                t("Aparência (sempre visível)"),
                                true,
                                Box::new(NoAction),
                                true,
                            )
                            .menu_with_check_and_disabled(
                                t("Paleta de comandos (sempre visível)"),
                                true,
                                Box::new(NoAction),
                                true,
                            )
                    },
                )
                .separator()
                .menu(t("Restaurar layout padrão"), Box::new(ResetBarsLayout))
        },
    )
}

/// Botão do rail que abre o popover de exportação (290px): título em caixa alta e uma linha
/// por formato, com selo da extensão (imagem: com descrição). As ações são as do catálogo.
#[expect(
    clippy::too_many_lines,
    reason = "Declarative GPUI menu builder; splitting obscures menu hierarchy."
)]
#[expect(
    clippy::too_many_arguments,
    reason = "Rail export trigger: identity, look, catalog group, SQL option and anchor side."
)]
pub(super) fn export_dropdown(
    g: &Glass,
    focus: &FocusHandle,
    id: &'static str,
    icon: IconName,
    tip: &'static str,
    group: &'static str,
    sql_records: bool,
    anchor: Anchor,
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
            .w(px(crate::constants::RAIL_BTN_PX))
            .h(px(crate::constants::RAIL_BTN_PX))
            .rounded(px(crate::constants::RAIL_BTN_RADIUS_PX))
            .icon(
                Icon::new(icon)
                    .size(px(crate::constants::RAIL_ICON_PX))
                    .text_color(g.text_faint),
            )
            .tooltip(tip)
            .map(|button| {
                motion::dropdown(id, button, anchor, focus.clone(), move |menu, _, _| {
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
                                            Icon::new(icon).size(px(15.)).text_color(g.text_muted),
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
                })
            }),
    )
}
