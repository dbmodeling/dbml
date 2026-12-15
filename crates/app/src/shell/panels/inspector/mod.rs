//! Inspector (painel de propriedades): orquestra a seleção atual e delega cada caso ao
//! submódulo correspondente. Aqui ficam também os widgets compartilhados entre as seções.

use super::*;

mod column_widgets;
mod columns;
mod enum_view;
mod extras;
mod indexes;
mod multi;
mod relation;
mod table;

/// Grupo da tabela selecionada (com a cor) e todos os grupos do esquema.
struct GroupInfo {
    group: Option<schema::Group>,
    tint: Option<Hsla>,
    all: Vec<(String, Hsla)>,
}

/// Dados da tabela selecionada compartilhados pelas seções COLUNAS e ÍNDICES.
#[derive(Clone, Copy)]
struct TableView<'a> {
    t: &'a schema::Table,
    refs: &'a [schema::Ref],
    t_qname: &'a String,
    editing: &'a Option<(EditTarget, Entity<InputState>)>,
    open_col_name: &'a Option<String>,
}

impl Shell {
    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI inspector builder; splitting obscures panel hierarchy."
    )]
    pub(in crate::shell) fn inspector(
        &self,
        g: &Glass,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (
            selection,
            selected,
            selected_enum,
            group,
            group_tint,
            all_groups,
            selected_ref,
            multi,
        ) = match self.doc() {
            Some(doc) => {
                let d = doc.diagram.read(cx);
                let sel = d.selection();
                let one = d.selected().map(|t| {
                    let qname = t.qualified_name();
                    (
                        t.clone(),
                        d.refs_of(&qname).into_iter().cloned().collect::<Vec<_>>(),
                    )
                });
                let one_enum = d.selected_enum().map(|en| {
                    let refs_by: Vec<(String, String)> = d
                        .schema()
                        .tables
                        .iter()
                        .flat_map(|t| {
                            t.columns
                                .iter()
                                .filter(|c| c.ty.rsplit('.').next().is_some_and(|ty| ty == en.name))
                                .map(move |c| (t.qualified_name(), c.name.clone()))
                        })
                        .collect();
                    (en.clone(), refs_by)
                });
                let group = one
                    .as_ref()
                    .and_then(|(t, _)| d.schema().group_of(&t.qualified_name()).cloned());
                let group_tint = group.as_ref().map(|gr| {
                    gr.color
                        .as_deref()
                        .and_then(hex)
                        .unwrap_or_else(|| crate::canvas::group_color(d.schema(), &gr.name))
                });
                let all_groups: Vec<(String, Hsla)> =
                    d.schema()
                        .groups
                        .iter()
                        .map(|gr| {
                            let c = gr.color.as_deref().and_then(hex).unwrap_or_else(|| {
                                crate::canvas::group_color(d.schema(), &gr.name)
                            });
                            (gr.name.clone(), c)
                        })
                        .collect();
                let sref = d.selected_ref().and_then(|(from, to)| {
                    d.schema()
                        .refs
                        .iter()
                        .find(|r| {
                            let fq = r.from.qualified_table();
                            let tq = r.to.qualified_table();
                            (fq == from.0
                                && r.from.column == from.1
                                && tq == to.0
                                && r.to.column == to.1)
                                || (fq == to.0
                                    && r.from.column == to.1
                                    && tq == from.0
                                    && r.to.column == from.1)
                        })
                        .cloned()
                });
                // seleção múltipla: (nome, cor do cartão, grupo)
                let multi: Vec<(String, Hsla, Option<String>)> = sel
                    .iter()
                    .map(|n| {
                        let gr = d.schema().group_of(n);
                        let color = d
                            .schema()
                            .tables
                            .iter()
                            .find(|t| t.qualified_name() == *n)
                            .and_then(|t| t.color.as_deref().and_then(hex))
                            .or_else(|| {
                                gr.map(|gr| {
                                    gr.color.as_deref().and_then(hex).unwrap_or_else(|| {
                                        crate::canvas::group_color(d.schema(), &gr.name)
                                    })
                                })
                            })
                            .unwrap_or(g.accent);
                        (n.clone(), color, gr.map(|gr| gr.name.clone()))
                    })
                    .collect();
                (
                    sel, one, one_enum, group, group_tint, all_groups, sref, multi,
                )
            }
            None => (
                Vec::new(),
                None,
                None,
                None,
                None,
                Vec::new(),
                None,
                Vec::new(),
            ),
        };
        let is_single_table = selection.len() <= 1 && selected.is_some();

        let (body, footer): (Div, Option<Div>) = if selection.len() > 1 {
            self.inspector_multi(g, &selection, &multi, cx)
        } else if let Some((t, refs)) = selected {
            let groups = GroupInfo {
                group,
                tint: group_tint,
                all: all_groups,
            };
            self.inspector_table(g, &t, &refs, groups, window, cx)
        } else if let Some(r) = selected_ref {
            self.inspector_relation(g, &r, cx)
        } else if let Some((en, refs_by)) = selected_enum {
            self.inspector_enum(g, &en, &refs_by, cx)
        } else {
            Self::inspector_empty(g, window)
        };
        div()
            .id("inspector")
            .role(Role::Region)
            .aria_label(crate::i18n::t("Inspetor"))
            .size_full()
            .flex()
            .flex_col()
            .bg(g.sidebar)
            .map(|d| {
                if self.bars.rail_side.is_right() {
                    d.border_r_1()
                } else {
                    d.border_l_1()
                }
            })
            .border_color(g.edge_soft)
            .text_size(TEXT_SM)
            .child(
                div()
                    .h(PANEL_HEADER_H)
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(14.))
                    .pr(px(8.))
                    .border_b_1()
                    .border_color(g.edge_soft)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::i18n::t("Propriedades"))
                    .child(div().flex_1())
                    .when(is_single_table, |d| {
                        d.child(
                            Button::new("inspector-more")
                                .ghost()
                                .small()
                                .w(px(24.))
                                .h(px(24.))
                                .rounded(px(5.))
                                .icon(
                                    Icon::new(IconName::Ellipsis)
                                        .size(px(14.))
                                        .text_color(g.text_faint),
                                )
                                .tooltip(crate::i18n::t("Mais opções"))
                                .map(|button| {
                                    motion::dropdown(
                                        "inspector-more-motion",
                                        button,
                                        Anchor::TopRight,
                                        self.focus.clone(),
                                        |menu, _, _| {
                                            menu.menu_with_icon(
                                                crate::i18n::t("Duplicar tabela"),
                                                Icon::new(IconName::Copy),
                                                Box::new(DuplicateTable),
                                            )
                                            .menu_with_icon(
                                                crate::i18n::t("Renomear"),
                                                Icon::new(IconName::SquarePen),
                                                Box::new(RenameSelected),
                                            )
                                            .menu_with_icon(
                                                crate::i18n::t("Revelar no DBML"),
                                                Icon::new(IconName::Code),
                                                Box::new(RevealInDbml),
                                            )
                                            .separator()
                                            .menu_with_icon(
                                                crate::i18n::t("Excluir tabela"),
                                                Icon::new(IconName::Trash),
                                                Box::new(DeleteSelection),
                                            )
                                        },
                                    )
                                }),
                        )
                    })
                    .child(Self::pane_icon_btn(
                        g,
                        "inspector-close",
                        IconName::ChevronsRight,
                        crate::i18n::t("Fechar propriedades"),
                        Box::new(ToggleInspector),
                    )),
            )
            .child(
                div()
                    .id("inspector-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(body)
                    .child(div().flex_1().border_t_1().border_color(g.edge_soft)),
            )
            .children(footer)
    }

    /// Nada selecionado: dica de uso e atalhos do canvas.
    fn inspector_empty(g: &Glass, window: &Window) -> (Div, Option<Div>) {
        let tip = |action: &dyn Action, ctx: &str, text: &'static str| {
            div()
                .flex()
                .justify_between()
                .items_center()
                .h(px(26.))
                .text_size(TEXT_SM)
                .text_color(g.text_muted)
                .child(text)
                .children(Kbd::binding_for_action(action, Some(ctx), window))
        };
        (
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(14.))
                    .py(SP_LG)
                    .child(
                        div()
                            .text_size(TEXT_BASE)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(g.text)
                            .child(crate::i18n::t("Nada selecionado")),
                    )
                    .child(
                        div()
                            .text_size(TEXT_SM)
                            .text_color(g.text_muted)
                            .child(crate::i18n::t("Clique em uma tabela para ver colunas, cor, grupo e relações. Shift+clique seleciona várias.")),
                    )
                    .child(div().h(px(1.)).my(SP_SM).bg(g.edge_soft))
                    .child(tip(&ToolSelect, actions::CANVAS, crate::i18n::t("Selecionar")))
                    .child(tip(&ToolHand, actions::CANVAS, crate::i18n::t("Mover a vista")))
                    .child(tip(&FitView, actions::CANVAS, crate::i18n::t("Ajustar à tela")))
                    .child(tip(&GroupSelection, actions::CTX, crate::i18n::t("Agrupar seleção")))
                    .child(tip(&ToggleEditor, actions::CTX, "Editor DBML"))
                    .child(tip(&OpenPalette, actions::CTX, crate::i18n::t("Todos os comandos"))),
                None,
            )
    }
}

/// Cabeçalho de seção do inspector (30px): chevron 13px, título 11px semibold e pílula opcional.
fn sec_header(
    g: &Glass,
    label: &'static str,
    count: Option<usize>,
    right: Option<AnyElement>,
) -> Div {
    div()
        .h(px(30.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(g.text_muted)
        .child(
            Icon::new(IconName::ChevronDown)
                .size(px(13.))
                .text_color(g.text_faint),
        )
        .child(label)
        .children(count.map(|n| {
            div()
                .px(px(6.))
                .rounded(px(9.))
                .bg(g.input)
                .font_family(FONT_MONO)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(g.text_faint)
                .child(n.to_string())
        }))
        .child(div().flex_1())
        .children(right)
}

/// Campo em edição: borda de acento + fundo sólido + anel de foco.
fn edit_box(g: &Glass, st: &Entity<InputState>) -> AnyElement {
    div()
        .w_full()
        .h(px(26.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(g.accent)
        .bg(g.input_solid)
        .shadow(vec![ring(g)])
        .flex()
        .items_center()
        .child(Input::new(st).small().appearance(false))
        .into_any_element()
}

/// Lixeira discreta (13px faint, vermelha no hover); o chamador liga o `on_click`.
fn trash(g: &Glass, id: SharedString, tip: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(tip)
        .flex_none()
        .p(px(4.))
        .rounded(px(5.))
        .cursor_pointer()
        .text_color(g.text_faint)
        .hover({
            let d = g.danger;
            move |s| s.text_color(d)
        })
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        .child(Icon::new(IconName::Trash).size(px(13.)))
}

/// Chip de índice/relação (22px, raio 6, mono 11px): ligado = acento 16% com borda acento 40%.
fn chip_btn(g: &Glass, id: SharedString, label: SharedString, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Switch)
        .h(px(22.))
        .px(px(7.))
        .flex_none()
        .rounded(px(6.))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .font_family(FONT_MONO)
        .text_size(px(11.))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(g.accent.opacity(0.16))
                .border_color(g.accent.opacity(0.40))
                .text_color(g.accent)
        })
        .when(!on, |d| {
            let f = g.text_faint;
            d.border_color(g.edge_strong)
                .text_color(g.text_muted)
                .hover(move |s| s.border_color(f))
        })
        .child(label)
}

/// Botão de rodapé Excluir (`30px`, `12.5px`, `g.danger`, com tecla `Del` opcional).
fn footer_danger(
    g: &Glass,
    id: &'static str,
    label: String,
    tip: &'static str,
    show_del_key: bool,
) -> Div {
    let aria = label.clone();
    div()
        .flex_none()
        .px(px(14.))
        .py(px(10.))
        .border_t_1()
        .border_color(g.edge_soft)
        .flex()
        .child(
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(aria)
                .flex_1()
                .h(px(30.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .text_size(px(12.5))
                .text_color(g.danger)
                .cursor_pointer()
                .hover({
                    let d = g.danger.opacity(0.10);
                    move |s| s.bg(d)
                })
                .tooltip(move |window, cx| {
                    Tooltip::new(tip)
                        .action(&DeleteSelection, Some(actions::CANVAS))
                        .build(window, cx)
                })
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(DeleteSelection), cx);
                })
                .child(Icon::new(IconName::Trash).size(px(13.)))
                .child(label)
                .when(show_del_key, |d| {
                    d.child(
                        div()
                            .ml(px(4.))
                            .font_family(FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(g.text_faint)
                            .child("Del"),
                    )
                }),
        )
}
