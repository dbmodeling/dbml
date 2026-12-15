//! Formulário do modal "Conectar ao banco…": tipo de banco, connection string, campos de
//! arquivo (SQLite) ou de rede (host, porta, banco, usuário, senha, schemas) e chave de SSL.

use super::super::*;
use super::{ConnectWidgets, toggle_reveal};
use crate::connect_db::{ConnectModel, engine_label, engine_menu};
use crate::constants as k;
use db_introspect::Dialect;
use db_introspect::saved::{SavedConnection, SavedConnections};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::menu::PopupMenuItem;

fn label(g: &Glass, text: &'static str, width: f32) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .text_size(px(k::DB_FIELD_LABEL_FONT_PX))
        .text_color(g.text_muted)
        .child(text)
}

fn field_box(g: &Glass) -> Div {
    div()
        .h(px(k::DB_FIELD_H_PX))
        .px(px(k::DB_FIELD_PAD_X_PX))
        .rounded(px(k::DB_FIELD_RADIUS_PX))
        .bg(g.input_solid)
        .border_1()
        .border_color(g.edge_strong)
        .flex()
        .items_center()
        .gap(px(k::DB_FORM_GAP_PX))
}

fn input_box(g: &Glass, field: &Entity<InputState>) -> Div {
    field_box(g)
        .flex_1()
        .child(Input::new(field).small().appearance(false))
}

fn line() -> Div {
    div().flex().items_center().gap(px(k::DB_FIELD_GAP_PX))
}

fn row(g: &Glass, text: &'static str, field: &Entity<InputState>) -> Div {
    line()
        .child(label(g, text, k::DB_FIELD_LABEL_W_PX))
        .child(input_box(g, field))
}

/// Formulário completo, conforme o banco escolhido (arquivo ou rede).
#[expect(
    clippy::too_many_arguments,
    reason = "Pure form render helper receiving precomputed saved-connection notices."
)]
pub(super) fn render_form(
    w: &ConnectWidgets,
    st: &ConnectModel,
    saved: &SavedConnections,
    g: &Glass,
    menu_focus: &FocusHandle,
    connecting: bool,
    duplicate: Option<SavedConnection>,
    name_clash: bool,
    weak_tls: bool,
) -> Div {
    let is_file = st.dialect == Dialect::Sqlite;
    let name_group = name_group_row(w, st, saved, g, menu_focus, connecting);
    let new_group_row = st.creating_group.then(|| {
        line()
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .child(input_box(g, &w.new_group))
    });
    let engine = engine_row(w, st, g, menu_focus, connecting);
    let conn_row = conn_row(w, st, g);
    // Erro curto da connection string logo abaixo, associado ao campo.
    let conn_error = st.url_error_text().map(|msg| {
        div()
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(rgb(crate::glass::DIAG_ERROR))
            .child(msg)
    });

    let dup_banner = duplicate.map(|dup| {
        let w_open = w.clone();
        let dup_clone = dup.clone();
        let avail = st.keychain_available;
        let msg = crate::i18n::t("Já existe \"{}\" com estes dados").replace("{}", &dup.name);
        div()
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(g.warning)
            .child(msg)
            .child(
                div()
                    .id(k::ID_DB_DUP_OPEN)
                    .text_color(g.accent)
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        w_open.load_saved(&dup_clone, avail, window, cx);
                    })
                    .child(crate::i18n::t("Abrir")),
            )
    });

    let clash_banner = name_clash.then(|| {
        let msg = crate::i18n::t("Já existe \"{}\" neste grupo").replace("{}", st.name.trim());
        div()
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(g.warning)
            .child(msg)
    });

    let missing_pw_banner = st.password_missing_notice.then(|| {
        div()
            .id(k::ID_DB_MISSING_PW_NOTICE)
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(g.warning)
            .child(crate::i18n::t("Senha salva não encontrada no cofre"))
    });

    let target_changed_banner = st.target_changed_notice.then(|| {
        div()
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(g.warning)
            .child(crate::i18n::t(
                "Senha do cofre invalidada porque o destino mudou. Informe a senha novamente.",
            ))
    });

    let weak_tls_banner = weak_tls.then(|| {
        div()
            .id(k::ID_DB_WEAK_TLS_BANNER)
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(g.warning)
            .child(Icon::new(IconName::TriangleAlert).size(px(12.)))
            .child(crate::i18n::t(k::SAVED_CONNECTIONS_WEAK_TLS_WARN_PT))
    });

    let saved_banner = st.saved_notice.as_ref().map(|msg| {
        div()
            .id(k::ID_DB_SAVED_NOTICE)
            .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
            .text_size(px(k::DB_ERROR_FONT_PX))
            .text_color(g.ok)
            .child(msg.clone())
    });

    let form = div()
        .flex()
        .flex_col()
        .gap(px(k::DB_FORM_GAP_PX))
        .px(px(k::DB_FORM_PAD_X_PX))
        .py(px(k::DB_FORM_PAD_Y_PX))
        .child(name_group)
        .children(new_group_row)
        .children(clash_banner)
        .children(dup_banner)
        .children(saved_banner)
        .child(engine)
        .child(conn_row)
        .children(conn_error);
    if is_file {
        form.child(sqlite_row(w, g))
    } else {
        network_fields(form, w, st, g)
            .child(save_password_row(w, st, g, connecting))
            .children(missing_pw_banner)
            .children(target_changed_banner)
            .child(tls_row(w, st, g, connecting))
            .children(weak_tls_banner)
    }
}

/// Linha superior: Nome (com placeholder sugerido ao vivo) + Grupo (combobox com "Novo grupo…").
fn name_group_row(
    w: &ConnectWidgets,
    st: &ConnectModel,
    saved: &SavedConnections,
    g: &Glass,
    menu_focus: &FocusHandle,
    connecting: bool,
) -> Div {
    let current_group_label = st
        .group_id
        .as_ref()
        .and_then(|gid| saved.groups.iter().find(|grp| grp.id == *gid))
        .map_or_else(
            || crate::i18n::t("Sem grupo").to_owned(),
            |grp| grp.name.clone(),
        );
    let trigger = Button::new(k::ID_DB_GROUP)
        .outline()
        .small()
        .w(px(140.))
        .label(current_group_label)
        .dropdown_caret(true)
        .disabled(connecting);
    let groups_clone = saved.groups.clone();
    let current_gid = st.group_id.clone();
    let w_menu = w.clone();
    let w_open = w.clone();
    let group_popover = motion::dropdown(
        k::ID_DB_GROUP_MENU,
        trigger,
        Anchor::TopLeft,
        menu_focus.clone(),
        move |menu, _, _| {
            let mut m = menu.min_w(px(160.)).item(
                PopupMenuItem::new(crate::i18n::t("Sem grupo"))
                    .checked(current_gid.is_none())
                    .on_click({
                        let w = w_menu.clone();
                        move |_, _, cx| {
                            w.model.update(cx, |m, cx| {
                                m.group_id = None;
                                m.creating_group = false;
                                cx.notify();
                            });
                        }
                    }),
            );
            for grp in &groups_clone {
                let gid = grp.id.clone();
                let checked = current_gid.as_ref() == Some(&gid);
                let w = w_menu.clone();
                m = m.item(
                    PopupMenuItem::new(grp.name.clone())
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            w.model.update(cx, |m, cx| {
                                m.group_id = Some(gid.clone());
                                m.creating_group = false;
                                cx.notify();
                            });
                        }),
                );
            }
            m.separator()
                .item(PopupMenuItem::new(crate::i18n::t("Novo grupo…")).on_click({
                    let w = w_menu.clone();
                    move |_, window, cx| {
                        w.model.update(cx, |m, cx| {
                            m.creating_group = true;
                            cx.notify();
                        });
                        let handle = w.new_group.read(cx).focus_handle(cx);
                        window.focus(&handle, cx);
                    }
                }))
        },
    )
    .open(st.group_menu_open)
    .on_open_change(move |open, _, cx| {
        let open = *open;
        w_open.model.update(cx, |m, cx| {
            m.group_menu_open = open;
            cx.notify();
        });
    });

    line()
        .child(label(g, crate::i18n::t("Nome"), k::DB_FIELD_LABEL_W_PX))
        .child(
            field_box(g)
                .id(k::ID_DB_NAME)
                .flex_1()
                .child(Input::new(&w.name).small().appearance(false)),
        )
        .child(label(g, crate::i18n::t("Grupo"), k::DB_FIELD_LABEL2_W_PX))
        .child(group_popover)
}

/// Checkbox "Salvar senha no cofre do sistema" (e "Atualizar senha salva" após falha de auth).
fn save_password_row(w: &ConnectWidgets, st: &ConnectModel, g: &Glass, connecting: bool) -> Div {
    let w_save = w.clone();
    let w_upd = w.clone();
    div()
        .pl(px(k::DB_FIELD_LABEL_W_PX + k::DB_FIELD_GAP_PX))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Checkbox::new(k::ID_DB_SAVE_PW)
                        .label(crate::i18n::t("Salvar senha no cofre do sistema"))
                        .checked(st.save_password && st.keychain_available)
                        .disabled(connecting || !st.keychain_available)
                        .on_click(move |checked, _, cx| {
                            let checked = *checked;
                            w_save.model.update(cx, |m, cx| {
                                m.save_password = checked;
                                cx.notify();
                            });
                        }),
                )
                .when(!st.keychain_available, |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(g.text_faint)
                            .child(crate::i18n::t("Cofre de senhas do sistema indisponível")),
                    )
                }),
        )
        .when(
            st.password_rejected && st.is_edit_mode() && st.keychain_available,
            |d| {
                d.child(
                    Checkbox::new(k::ID_DB_UPDATE_PW)
                        .label(crate::i18n::t("Atualizar senha salva"))
                        .checked(st.update_saved_password)
                        .disabled(connecting)
                        .on_click(move |checked, _, cx| {
                            let checked = *checked;
                            w_upd.model.update(cx, |m, cx| {
                                m.update_saved_password = checked;
                                cx.notify();
                            });
                        }),
                )
            },
        )
}

/// Banco: dropdown com o mesmo menu do kit da barra de título (teclado, Esc).
fn engine_row(
    w: &ConnectWidgets,
    st: &ConnectModel,
    g: &Glass,
    menu_focus: &FocusHandle,
    connecting: bool,
) -> Div {
    let trigger = Button::new(k::ID_DB_ENGINE)
        .outline()
        .small()
        .w(px(k::DB_ENGINE_TRIGGER_W_PX))
        .label(engine_label(st.dialect))
        .dropdown_caret(true)
        .disabled(connecting);
    let menu_w = w.clone();
    let open_w = w.clone();
    let key_w = w.clone();
    let popover = motion::dropdown(
        k::ID_DB_ENGINE_MENU,
        trigger,
        Anchor::TopLeft,
        menu_focus.clone(),
        move |menu, _, cx| {
            let current = menu_w.model.read(cx).dialect;
            engine_menu(current).into_iter().fold(
                menu.min_w(px(k::DB_ENGINE_MENU_W_PX)),
                |m, item| {
                    let w = menu_w.clone();
                    m.item(
                        PopupMenuItem::new(item.label)
                            .checked(item.checked)
                            .disabled(!item.enabled)
                            .on_click(move |_, window, cx| {
                                w.select_engine(item.dialect, window, cx);
                            }),
                    )
                },
            )
        },
    )
    .open(st.engine_menu_open)
    .on_open_change(move |open, _, cx| {
        let open = *open;
        open_w.model.update(cx, |m, cx| {
            m.engine_menu_open = open;
            cx.notify();
        });
    });
    line()
        .child(label(
            g,
            crate::i18n::t("Tipo de banco"),
            k::DB_FIELD_LABEL_W_PX,
        ))
        .child(
            div()
                // seta para baixo também abre a lista (Enter/Espaço vêm do botão)
                .on_key_down(move |ev, _, cx| {
                    if ev.keystroke.key == k::KEY_ARROW_DOWN
                        && !key_w.model.read(cx).engine_menu_open
                    {
                        key_w.model.update(cx, |m, cx| {
                            m.engine_menu_open = true;
                            cx.notify();
                        });
                        cx.stop_propagation();
                    }
                })
                .child(popover),
        )
}

/// Connection string (mono) + Copiar.
fn conn_row(w: &ConnectWidgets, st: &ConnectModel, g: &Glass) -> Div {
    let copy_btn = {
        let w = w.clone();
        Button::new(k::ID_DB_CONN_COPY)
            .ghost()
            .xsmall()
            .icon(IconName::Copy)
            .tooltip(crate::i18n::t("Copiar connection string"))
            .accessibility_label(crate::i18n::t("Copiar connection string"))
            .disabled(st.url.is_empty())
            .on_click(move |_, _, cx| {
                let text = w.model.read(cx).copy_text(&w.password_text(cx));
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            })
    };
    line()
        .child(label(g, "Connection string", k::DB_FIELD_LABEL_W_PX))
        .child(
            field_box(g)
                .flex_1()
                .when(st.url_error.is_some(), |d| {
                    d.border_color(rgb(crate::glass::DIAG_ERROR))
                })
                .child(
                    div()
                        .flex_1()
                        .font_family(FONT_MONO)
                        .text_size(px(k::DB_CONN_FONT_PX))
                        .child(Input::new(&w.conn).small().appearance(false)),
                )
                .child(copy_btn),
        )
}

/// SQLite: caminho do arquivo + "Procurar…".
fn sqlite_row(w: &ConnectWidgets, g: &Glass) -> Div {
    let pick = {
        let w = w.clone();
        dialog_btn(
            g,
            k::ID_DB_PICK_FILE,
            crate::i18n::t("Procurar…"),
            None,
            false,
            true,
            true,
        )
        .h(px(k::DB_FIELD_H_PX))
        .text_color(g.text)
        .on_click(move |_, window, cx| {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(crate::i18n::t("Selecione o banco SQLite").into()),
            });
            let w = w.clone();
            window
                .spawn(cx, async move |cx| {
                    let Ok(Ok(Some(paths))) = rx.await else {
                        return;
                    };
                    let Some(p) = paths.into_iter().next() else {
                        return;
                    };
                    cx.update(|window, cx| {
                        w.path.update(cx, |e, cx| {
                            e.set_value(p.display().to_string(), window, cx);
                        });
                        w.field_edited(window, cx);
                    })
                    .ok();
                })
                .detach();
        })
    };
    line()
        .child(
            div()
                .flex_1()
                .child(row(g, crate::i18n::t("Arquivo"), &w.path)),
        )
        .child(pick)
}

/// Bancos de rede: host/porta, banco, usuário/senha (com mostrar/ocultar) e schemas.
fn network_fields(form: Div, w: &ConnectWidgets, st: &ConnectModel, g: &Glass) -> Div {
    let eye = {
        let w = w.clone();
        let text = crate::i18n::t(if st.revealed {
            "Ocultar senha"
        } else {
            "Mostrar senha"
        });
        Button::new(k::ID_DB_PASSWORD_REVEAL)
            .ghost()
            .xsmall()
            .icon(if st.revealed {
                IconName::EyeOff
            } else {
                IconName::Eye
            })
            .toggled(st.revealed)
            .tooltip(text)
            .accessibility_label(text)
            .on_click(move |_, window, cx| {
                toggle_reveal(&w.model, &w.password, &w.conn, window, cx);
            })
    };
    form.child(
        row(g, "Host", &w.host)
            .child(label(g, crate::i18n::t("Porta"), k::DB_FIELD_LABEL2_W_PX))
            .child(
                input_box(g, &w.port)
                    .flex_none()
                    .w(px(k::DB_PORT_FIELD_W_PX)),
            ),
    )
    .child(row(g, crate::i18n::t("Banco"), &w.database))
    .child(
        row(g, crate::i18n::t("Usuário"), &w.user)
            .child(label(g, crate::i18n::t("Senha"), k::DB_FIELD_LABEL2_W_PX))
            .child(
                field_box(g)
                    .flex_1()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&w.password).small().appearance(false)),
                    )
                    .child(eye),
            ),
    )
    .child(row(g, "Schemas", &w.schemas))
}

/// Linha "TLS": chave "Usar SSL" e, ligada, "Verificar certificado".
fn tls_row(w: &ConnectWidgets, st: &ConnectModel, g: &Glass, connecting: bool) -> Div {
    let ssl_on = st.tls != db_introspect::TlsMode::Disable;
    let verify_cert = st.tls == db_introspect::TlsMode::Verify;
    let w_toggle = w.clone();
    let switch_track = div()
        .w(px(k::TLS_SWITCH_W_PX))
        .h(px(k::TLS_SWITCH_H_PX))
        .p(px(k::TLS_SWITCH_PAD_PX))
        .rounded(px(k::TLS_SWITCH_RADIUS_PX))
        .bg(if ssl_on { g.accent } else { g.edge_strong })
        .flex()
        .items_center()
        .when(ssl_on, Styled::justify_end)
        .child(
            div()
                .w(px(k::TLS_SWITCH_THUMB_PX))
                .h(px(k::TLS_SWITCH_THUMB_PX))
                .rounded(px(k::TLS_SWITCH_RADIUS_PX))
                .bg(gpui::white()),
        );
    let ssl_toggle = div()
        .id(k::ID_TLS_TOGGLE)
        .flex()
        .items_center()
        .gap(px(k::DB_FORM_GAP_PX))
        .when(!connecting, |d| {
            d.cursor_pointer().on_click(move |_, window, cx| {
                w_toggle.model.update(cx, |m, _| {
                    m.tls = if ssl_on {
                        db_introspect::TlsMode::Disable
                    } else {
                        db_introspect::TlsMode::Require
                    };
                    m.trust_cert = false;
                });
                w_toggle.refresh(window, cx);
            })
        })
        .child(switch_track)
        .child(
            div()
                .text_size(px(k::TLS_LABEL_FONT_PX))
                .text_color(g.text)
                .child(crate::i18n::t("Usar SSL")),
        );
    let mut tls_row = div()
        .flex()
        .items_center()
        .gap(px(k::TLS_CTRL_GAP_PX))
        .child(ssl_toggle);
    if ssl_on {
        let w_verify = w.clone();
        tls_row = tls_row.child(
            Checkbox::new(k::ID_TLS_VERIFY_CERT)
                .label(crate::i18n::t("Verificar certificado"))
                .checked(verify_cert)
                .disabled(connecting)
                .on_click(move |checked, window, cx| {
                    let checked = *checked;
                    w_verify.model.update(cx, |m, _| {
                        m.tls = if checked {
                            db_introspect::TlsMode::Verify
                        } else {
                            db_introspect::TlsMode::Require
                        };
                        m.trust_cert = false;
                    });
                    w_verify.refresh(window, cx);
                }),
        );
    }
    div()
        .flex()
        .items_center()
        .gap(px(k::TLS_ROW_GAP_PX))
        .child(
            div()
                .w(px(k::TLS_LABEL_WIDTH_PX))
                .flex_none()
                .text_size(px(k::TLS_LABEL_FONT_PX))
                .text_color(g.text_muted)
                .child(k::TLS_FIELD_LABEL),
        )
        .child(tls_row)
}
