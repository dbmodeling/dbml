//! Partes da tela do `Shell`: titlebar, rail, painel lateral, inspector, editor e barra
//! de status. Aqui ficam só a fiação dos submódulos e as primitivas de lista compartilhadas.

use super::*;

mod appearance;
mod inspector;
mod menus;
mod rail;
mod sidebar_chrome;
mod sidebar_connections;
mod sidebar_schema;
mod titlebar;
mod titlebar_parts;
mod workspace_chrome;

pub(in crate::shell) use sidebar_connections::ConnectionsUiState;

impl Shell {
    /// Cabeçalho de seção de painel lateral (30px): chevron 13px, título 11px semibold e pílula de contagem.
    fn list_section(
        g: &Glass,
        id: &'static str,
        text: impl Into<SharedString>,
        count: Option<usize>,
        collapsed: bool,
    ) -> Stateful<Div> {
        let text: SharedString = text.into();
        div()
            .id(id)
            .role(Role::Button)
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(30.))
            .pl(px(10.))
            .pr(px(12.))
            .cursor_pointer()
            .child(
                Icon::new(if collapsed {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .size(px(13.))
                .text_color(g.text_faint),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text_muted)
                    .child(text.to_uppercase()),
            )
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
    }

    /// Linha de lista sem comportamento (grupos, relações): 28px, margem 6px, padding 8px, raio 6px.
    fn plain_row(g: &Glass) -> Div {
        div()
            .mx(px(6.))
            .h(LIST_ROW_H)
            .px(px(8.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(SP_SM)
            .text_size(px(12.5))
            .text_color(g.text_muted)
    }

    /// Linha clicável; ativa usa `sel` + `sel_shadow` (sem brasa).
    fn row(g: &Glass, id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Button)
            .mx(px(6.))
            .h(LIST_ROW_H)
            .px(px(8.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(SP_SM)
            .text_size(px(12.5))
            .cursor_pointer()
            .text_color(if on { g.text } else { g.text_muted })
            .when(on, |d| d.bg(g.sel).shadow(sel_shadow(g.mode)))
            .when(!on, |d| {
                let h = g.hover;
                d.hover(move |s| s.bg(h))
            })
            .active({
                let a = g.active;
                move |s| s.bg(a)
            })
    }

    /// Botão de ícone de cabeçalho de painel (14px, padding 4px, sem fundo até o hover).
    fn pane_icon_btn(
        g: &Glass,
        id: &'static str,
        icon: IconName,
        tip: &'static str,
        action: Box<dyn Action>,
    ) -> Stateful<Div> {
        let tip_action = action.boxed_clone();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(tip)
            .p(px(4.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(g.text_faint)
            .hover({
                let (h, t) = (g.hover, g.text);
                move |s| s.bg(h).text_color(t)
            })
            .tooltip(move |window, cx| {
                Tooltip::new(tip)
                    .action(tip_action.as_ref(), Some(actions::CTX))
                    .build(window, cx)
            })
            .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            .child(Icon::new(icon).size(px(14.)))
    }

    /// Linha de arquivo (28px) do painel Projeto: nome em mono 12.5px e contagem `"N tab"` em mono 11px.
    fn file_row(
        g: &Glass,
        id: impl Into<ElementId>,
        name: String,
        tables: usize,
        on: bool,
        dirty: bool,
    ) -> Stateful<Div> {
        Self::row(g, id, on)
            .aria_label(name.clone())
            .child(
                Icon::new(IconName::FileCode)
                    .size(px(14.))
                    .text_color(if on { g.accent } else { g.text_faint }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_size(px(12.5))
                    .child(name),
            )
            .child(
                div()
                    .font_family(FONT_MONO)
                    .text_size(px(11.))
                    .text_color(g.text_faint)
                    .child(format!("{tables} tab")),
            )
            .when(dirty, |r| {
                r.child(div().size(px(6.)).rounded_full().bg(g.accent))
            })
    }
}
