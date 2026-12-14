//! Seções DBML 2026 do inspector: propriedades customizadas (D13) e dados de exemplo (D6).

use super::column_widgets::inline_col_field;
use super::*;

type Editing = Option<(EditTarget, Entity<InputState>)>;

/// Botão discreto `×`/`+` das listas de propriedades e registros.
fn glyph_button(id: SharedString, aria: &'static str, glyph: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria)
        .flex_none()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .cursor_pointer()
        .text_size(px(11.))
        .child(glyph)
}

/// Botão `+` que cria uma propriedade com chave livre em `owner`.
pub(super) fn add_property_button(
    g: &Glass,
    owner: &PropOwner,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let owner = owner.clone();
    glyph_button(
        SharedString::from(format!("add-prop-{owner:?}")),
        crate::i18n::t("Adicionar propriedade"),
        "+",
    )
    .text_color(g.accent)
    .on_click(cx.listener(move |this, _, window, cx| {
        this.edit_text(false, window, cx, |text| {
            dbml_edit::add_custom_property(text, owner.target())
        });
    }))
    .into_any_element()
}

/// Lista de propriedades de `owner`, com chave e valor editáveis no lugar.
pub(super) fn properties_list(
    g: &Glass,
    owner: &PropOwner,
    props: &std::collections::BTreeMap<String, schema::CustomProperty>,
    editing: &Editing,
    cx: &mut Context<Shell>,
) -> Div {
    let mut list = div().flex().flex_col().gap(px(4.));
    for prop in props.values() {
        let id = |part: &str| SharedString::from(format!("prop-{part}-{owner:?}-{}", prop.key));
        let key = inline_col_field(
            g,
            id("key"),
            crate::i18n::t("Editar chave da propriedade"),
            "",
            Some(&prop.key),
            true,
            EditTarget::PropKey(owner.clone(), prop.key.clone()),
            editing.as_ref(),
            cx,
        );
        let value = inline_col_field(
            g,
            id("value"),
            crate::i18n::t("Editar valor da propriedade"),
            "''",
            Some(&prop.value),
            true,
            EditTarget::PropValue(owner.clone(), prop.key.clone(), prop.value.clone()),
            editing.as_ref(),
            cx,
        );
        let (del_owner, del_key) = (owner.clone(), prop.key.clone());
        let delete = glyph_button(id("del"), crate::i18n::t("Excluir propriedade"), "×")
            .text_color(g.text_faint)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.edit_text(false, window, cx, |text| {
                    dbml_edit::set_custom_property(text, del_owner.target(), &del_key, None)
                });
            }));
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(key)
                .child(value)
                .child(delete),
        );
    }
    list
}

/// Linha `row` de `Records`: uma célula editável por coluna e o botão de excluir.
pub(super) fn record_row(
    g: &Glass,
    table: &str,
    columns: &[String],
    row: usize,
    literals: &[String],
    editing: &Editing,
    cx: &mut Context<Shell>,
) -> Div {
    let mut cells = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
    for (col, name) in columns.iter().enumerate() {
        let literal = literals.get(col).map(String::as_str).unwrap_or_default();
        cells = cells.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(crate::constants::RECORD_CELL_LABEL_W_PX))
                        .flex_none()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_size(px(10.5))
                        .text_color(g.text_faint)
                        .child(name.clone()),
                )
                .child(inline_col_field(
                    g,
                    SharedString::from(format!("rec-{table}-{row}-{col}")),
                    crate::i18n::t("Editar célula"),
                    "null",
                    Some(literal),
                    true,
                    EditTarget::RecordCell(table.to_string(), row, col, literal.to_string()),
                    editing.as_ref(),
                    cx,
                )),
        );
    }
    let tbl = table.to_string();
    div()
        .flex()
        .items_start()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(5.))
        .bg(g.hover)
        .child(cells)
        .child(
            glyph_button(
                SharedString::from(format!("del-rec-{row}")),
                crate::i18n::t("Excluir linha"),
                "×",
            )
            .text_color(g.text_faint)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.edit_text(false, window, cx, |text| {
                    dbml_edit::delete_record_row(text, &tbl, row)
                });
            })),
        )
}
