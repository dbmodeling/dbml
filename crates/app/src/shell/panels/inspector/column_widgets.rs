//! Widgets auxiliares da seção COLUNAS do inspector (campos inline, sugestões de tipo e presets).

use super::*;

/// Campo inline clicável de propriedade de coluna (padrão, check ou nota).
#[allow(clippy::too_many_arguments)]
pub(super) fn inline_col_field(
    g: &Glass,
    id: SharedString,
    aria: &'static str,
    placeholder: &'static str,
    value: Option<&str>,
    mono: bool,
    target: EditTarget,
    editing: Option<&(EditTarget, Entity<InputState>)>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if let Some((tg, st)) = editing
        && *tg == target
    {
        return div()
            .flex_1()
            .min_w_0()
            .child(edit_box(g, st))
            .into_any_element();
    }
    let val = value.unwrap_or_default().to_string();
    let has = !val.is_empty();
    let display = if has {
        val.clone()
    } else {
        placeholder.to_string()
    };
    let mut el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria)
        .flex_1()
        .min_w_0()
        .h(px(26.))
        .px(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(g.edge_soft)
        .flex()
        .items_center()
        .text_size(px(12.))
        .text_color(if has { g.text } else { g.text_faint })
        .cursor_text()
        .on_click(cx.listener(move |this, _, window, cx| {
            this.start_edit(target.clone(), val.clone(), window, cx);
        }))
        .child(div().truncate().child(display));
    if mono {
        el = el.font_family(FONT_MONO);
    }
    el.into_any_element()
}

/// Chips de templates rápidos de coluna exibidos ao final da seção COLUNAS.
pub(super) fn column_presets_bar(g: &Glass, cx: &mut Context<Shell>) -> Div {
    div()
        .pt(px(8.))
        .px(px(6.))
        .flex()
        .flex_wrap()
        .gap(px(4.))
        .children(dbml_edit::ColumnPreset::all().into_iter().map(|preset| {
            div()
                .id(SharedString::from(format!("insp-preset-{}", preset.id())))
                .role(Role::Button)
                .aria_label(preset.label())
                .h(px(24.))
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(5.))
                .border_1()
                .border_color(g.edge_soft)
                .text_size(px(11.5))
                .text_color(g.text_muted)
                .cursor_pointer()
                .hover({
                    let (h, t) = (g.hover, g.text);
                    move |s| s.bg(h).text_color(t)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_column_preset(preset, window, cx);
                }))
                .child(
                    Icon::new(IconName::Plus)
                        .size(px(11.))
                        .text_color(g.text_faint),
                )
                .child(preset.label())
        }))
}

/// Lista de sugestões de tipo exibida sob o campo de tipo em edição.
pub(super) fn type_suggestions_box(
    g: &Glass,
    qname: &str,
    col_name: &str,
    suggestions: Vec<(&str, &str)>,
    cx: &mut Context<Shell>,
) -> Div {
    let mut sugg_box = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .p(px(4.))
        .rounded(px(9.))
        .bg(g.modal.alpha(1.))
        .border_1()
        .border_color(g.edge_strong)
        .shadow_md()
        .child(
            div()
                .h(px(22.))
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.))
                .text_size(px(10.5))
                .text_color(g.text_faint)
                .child(crate::i18n::t("Sugestões"))
                .child("Esc"),
        );
    for (si, (s_type, s_desc)) in suggestions.into_iter().enumerate() {
        let opt_type = s_type.to_string();
        let (tbl, cl) = (qname.to_string(), col_name.to_string());
        sugg_box = sugg_box.child(
            div()
                .id(SharedString::from(format!(
                    "type-opt-{tbl}-{cl}-{opt_type}"
                )))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(si == 0, |d| d.bg(g.hover))
                .hover(|s| s.bg(g.hover))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.apply_column_type(&tbl, &cl, &opt_type, window, cx);
                    }),
                )
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(g.text)
                        .child(s_type.to_string()),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(g.text_faint)
                        .child(s_desc.to_string()),
                ),
        );
    }
    sugg_box
}
