//! Status do modal "Conectar ao banco…": faixa de status, ações do erro, detalhes, avisos e
//! botões do rodapé (testar, conectar, cancelar, substituir/inserir).

use super::super::*;
use super::ConnectWidgets;
use crate::connect_db::{ConnectModel, Status, introspect_blocking, test_blocking};
use crate::constants as k;
use crate::saved_connections::DocumentOrigin;
use zeroize::Zeroizing;

/// Botão "Salvar" (secundário; não exige teste nem fecha o diálogo).
pub(super) fn save_btn(
    w: &ConnectWidgets,
    shell_entity: &Entity<Shell>,
    g: &Glass,
    st: &ConnectModel,
    connecting: bool,
) -> Stateful<Div> {
    let w = w.clone();
    let shell_entity = shell_entity.clone();
    let enabled = !connecting && st.dialect != db_introspect::Dialect::Oracle;
    let b = dialog_btn(
        g,
        k::ID_DB_SAVE,
        crate::i18n::t("Salvar"),
        None,
        false,
        true,
        enabled,
    );
    if !enabled {
        return b;
    }
    b.on_click(move |_, window, cx| {
        w.save_connection(&shell_entity, false, window, cx);
    })
}

/// Botão "Salvar como nova" (exibido no modo edição).
pub(super) fn save_as_new_btn(
    w: &ConnectWidgets,
    shell_entity: &Entity<Shell>,
    g: &Glass,
    connecting: bool,
) -> Stateful<Div> {
    let w = w.clone();
    let shell_entity = shell_entity.clone();
    let b = dialog_btn(
        g,
        k::ID_DB_SAVE_AS_NEW,
        crate::i18n::t("Salvar como nova"),
        None,
        false,
        true,
        !connecting,
    );
    if connecting {
        return b;
    }
    b.on_click(move |_, window, cx| {
        w.save_connection(&shell_entity, true, window, cx);
    })
}

/// Dispara Testar ou Conectar/Comparar (reutilizado pelo botão e por `secondary-enter`).
#[expect(
    clippy::too_many_lines,
    reason = "Async connect/test handler coordinating secret update, origin tracking, and diff."
)]
pub(super) fn trigger_connect(
    w: &ConnectWidgets,
    shell_entity: &Entity<Shell>,
    test: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let compare = w.compare;
    w.flush_string(window, cx);
    let pw_for_update = w.password_text(cx);
    let params = w.model.read(cx).params(&pw_for_update);
    w.commit_schema_text(window, cx);
    let filter = w.model.read(cx).schemas.clone();
    let editing_info = {
        let m = w.model.read(cx);
        (
            m.editing_id.clone(),
            m.editing_rev,
            m.password_rejected && m.update_saved_password,
        )
    };
    w.model.update(cx, |m, cx| {
        m.reset_result();
        m.status = Status::Connecting;
        cx.notify();
    });
    let w = w.clone();
    let shell_entity = shell_entity.clone();
    window
        .spawn(cx, async move |cx| {
            let exec = cx.background_executor().clone();
            if test {
                let result = exec
                    .spawn(async move { test_blocking(&params, filter) })
                    .await;
                cx.update(|_, cx| {
                    w.model.update(cx, |m, cx| {
                        m.finish_test(result);
                        cx.notify();
                    });
                })
                .ok();
            } else {
                let result = exec
                    .spawn({
                        let (params, filter) = (params.clone(), filter.clone());
                        async move { introspect_blocking(&params, filter, compare) }
                    })
                    .await;
                cx.update(|window, cx| {
                    let is_err_auth = result
                        .as_ref()
                        .err()
                        .is_some_and(|e| ConnectModel::is_auth_rejection(e));
                    w.model.update(cx, |m, cx| {
                        m.finish(result);
                        if is_err_auth && m.is_edit_mode() {
                            m.password_rejected = true;
                        } else if m.can_apply() {
                            m.password_rejected = false;
                            m.password_missing_notice = false;
                            m.target_changed_notice = false;
                        }
                        cx.notify();
                    });
                    if is_err_auth && w.model.read(cx).is_edit_mode() {
                        w.password
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        let handle = w.password.read(cx).focus_handle(cx);
                        window.focus(&handle, cx);
                    }
                    // conectou: a senha volta a ficar oculta
                    if !w.model.read(cx).revealed {
                        w.password.update(cx, |s, cx| {
                            s.set_masked(true, window, cx);
                        });
                        w.refresh(window, cx);
                    }
                    let (can_apply, dbml, warnings) = {
                        let model = w.model.read(cx);
                        (
                            model.can_apply(),
                            model.dbml.clone(),
                            model.warnings.join("\n"),
                        )
                    };
                    if can_apply {
                        let (editing_id, editing_rev, should_update_pw) = editing_info;
                        if let Some(cid) = editing_id {
                            shell_entity.update(cx, |s, cx| {
                                if let Some(ctrl) = s.connections.controller.as_mut() {
                                    ctrl.state_mut().set_document_origin(Some(DocumentOrigin {
                                        connection_id: cid.clone(),
                                        rev: editing_rev,
                                    }));
                                    if should_update_pw
                                        && !pw_for_update.is_empty()
                                        && let Some(prev) = ctrl.state().connection(&cid).cloned()
                                    {
                                        let mut updated = prev.clone();
                                        updated.password_saved = true;
                                        let _ = ctrl.update_connection(
                                            &prev,
                                            updated,
                                            Some(Zeroizing::new(pw_for_update.clone())),
                                        );
                                    }
                                }
                                cx.notify();
                            });
                        } else {
                            let filter_clone = filter.clone();
                            shell_entity.update(cx, |s, cx| {
                                s.record_unsaved_connection_success(&params, filter_clone, cx);
                            });
                        }
                    }
                    if compare && can_apply {
                        let database = database_source(&params, filter);
                        shell_entity.update(cx, |s, cx| {
                            s.start_database_diff(&dbml, database, cx);
                        });
                        w.model.update(cx, |m, _| m.close());
                        window.close_dialog(cx);
                        if !warnings.is_empty() {
                            window.push_notification(warnings, cx);
                        }
                    } else if can_apply && !shell_entity.read(cx).has_doc_content(cx) {
                        // nada a substituir (sem documento ou documento vazio): aplica direto
                        let current = w.model.read(cx).clone();
                        shell_entity.update(cx, |s, cx| {
                            s.ensure_doc_for_import(window, cx);
                            s.edit_text(true, window, cx, move |existing| {
                                Some(current.build_merged_source(existing, true))
                            });
                            if let Some(doc) = s.doc() {
                                doc.diagram.update(cx, |d, cx| {
                                    d.fit();
                                    cx.notify();
                                });
                            }
                        });
                        w.model.update(cx, |m, _| m.close());
                        window.close_dialog(cx);
                        if !warnings.is_empty() {
                            window.push_notification(warnings, cx);
                        }
                    }
                })
                .ok();
            }
        })
        .detach();
}

/// Botão de ação: `test` só confere as credenciais e lista os schemas.
pub(super) fn action_btn(
    w: &ConnectWidgets,
    shell_entity: &Entity<Shell>,
    g: &Glass,
    id: &'static str,
    test: bool,
    connecting: bool,
) -> Stateful<Div> {
    let compare = w.compare;
    let w = w.clone();
    let shell_entity = shell_entity.clone();
    let label = match (test, connecting) {
        (true, _) => crate::i18n::t("Testar conexão"),
        (false, true) => crate::i18n::t("Conectando…"),
        (false, false) if compare => crate::i18n::t("Comparar"),
        (false, false) => crate::i18n::t("Conectar"),
    };
    let b = dialog_btn(
        g,
        id,
        label,
        test.then_some(IconName::PlugZap),
        !test,
        test,
        !connecting,
    );
    if connecting {
        return b;
    }
    b.on_click(move |_, window, cx| {
        trigger_connect(&w, &shell_entity, test, window, cx);
    })
}

/// O alvo da comparação, sem credenciais.
fn database_source(
    params: &db_introspect::ConnectionParams,
    schemas: Vec<String>,
) -> crate::canvas::DatabaseSource {
    crate::canvas::DatabaseSource {
        label: params
            .to_url()
            .map(|url| db_introspect::target_label(&url))
            .unwrap_or_default(),
        dialect: params.dialect.into(),
        schemas,
    }
}

/// Contexto dos botões "Substituir"/"Inserir" (aplicar o DBML lido ao documento).
pub(super) struct ApplyButtons<'a> {
    pub(super) g: &'a Glass,
    pub(super) model: &'a Entity<ConnectModel>,
    pub(super) shell_entity: &'a Entity<Shell>,
    pub(super) can_apply: bool,
    pub(super) no_conflicts: bool,
    pub(super) has_existing: bool,
}

impl ApplyButtons<'_> {
    fn button(
        &self,
        id: &'static str,
        label: String,
        replace: bool,
        primary: bool,
    ) -> Stateful<Div> {
        let model = self.model.clone();
        let shell_entity = self.shell_entity.clone();
        let has_existing = self.has_existing;
        let enabled = self.can_apply && (replace || self.no_conflicts);
        let b = dialog_btn(self.g, id, label, None, primary, !primary, enabled);
        if !enabled {
            return b;
        }
        b.on_click(move |_, window, cx| {
            if replace && has_existing && !model.read(cx).confirm_replace {
                model.update(cx, |m, cx| {
                    m.confirm_replace = true;
                    cx.notify();
                });
                return;
            }
            let current = model.read(cx).clone();
            shell_entity.update(cx, |s, cx| {
                s.ensure_doc_for_import(window, cx);
                s.edit_text(replace, window, cx, move |existing| {
                    Some(current.build_merged_source(existing, replace))
                });
                if let Some(doc) = s.doc() {
                    doc.diagram.update(cx, |d, cx| {
                        d.fit();
                        cx.notify();
                    });
                }
            });
            model.update(cx, |m, _| m.close());
            window.close_dialog(cx);
        })
    }
}

/// Texto da faixa de status conforme o estado da conexão.
pub(super) fn status_line(st: &ConnectModel, failed_hint: Option<&'static str>) -> Div {
    match &st.status {
        Status::Idle => div().child(crate::i18n::t(
            "Somente leitura: apenas o catálogo é lido, nunca os seus dados.",
        )),
        Status::Connecting => div().child(crate::i18n::t("Conectando e lendo o esquema…")),
        Status::Failed(_) => div()
            .text_color(rgb(crate::glass::DIAG_ERROR))
            .child(failed_hint.unwrap_or_default()),
        Status::Tested(msg) => div().child(msg.clone()),
        Status::Ready => div().child(
            crate::i18n::t(if st.tables == 1 {
                "{} tabela encontrada. Substitua o documento ou insira-a."
            } else {
                "{} tabelas encontradas. Substitua o documento ou insira-as."
            })
            .replace("{}", &st.tables.to_string()),
        ),
    }
}

/// Faixa de status com ícone (escudo quando ok, alerta quando falhou).
pub(super) fn status_banner(g: &Glass, is_failed: bool, status_line: Div) -> Stateful<Div> {
    div()
        .id(k::ID_DB_STATUS)
        .max_h(px(k::DB_STATUS_MAX_H_PX))
        .overflow_y_scroll()
        .mx(px(k::DB_FORM_PAD_X_PX))
        .mt(px(k::DB_STATUS_MARGIN_TOP_PX))
        .px(px(k::DB_STATUS_PAD_X_PX))
        .py(px(k::DB_STATUS_PAD_Y_PX))
        .rounded(px(k::DB_STATUS_RADIUS_PX))
        .bg(g.input)
        .flex()
        .items_start()
        .gap(px(k::DB_FORM_GAP_PX))
        .text_size(px(k::DB_FIELD_LABEL_FONT_PX))
        .text_color(g.text_muted)
        .child(
            Icon::new(if is_failed {
                IconName::TriangleAlert
            } else {
                IconName::ShieldCheck
            })
            .size(px(k::DB_STATUS_ICON_PX))
            .mt(px(2.0))
            .flex_none()
            .text_color(if is_failed {
                rgb(crate::glass::DIAG_ERROR).into()
            } else {
                g.ok
            }),
        )
        .child(div().flex_1().min_w_0().child(status_line))
}

/// Ações oferecidas após uma falha: exigir TLS e mostrar/ocultar os detalhes do erro.
pub(super) fn error_actions(
    w: &ConnectWidgets,
    g: &Glass,
    st: &ConnectModel,
    show_details_toggle: bool,
    offer_tls_require: bool,
    connecting: bool,
) -> Div {
    let w_tls = w.clone();
    let w_det = w.clone();
    let details_label = crate::i18n::t(if st.show_error_details {
        "Ocultar detalhes"
    } else {
        "Detalhes"
    });
    div()
        .flex()
        .items_center()
        .gap(px(k::DB_FORM_GAP_PX))
        .px(px(k::DB_FORM_PAD_X_PX))
        .pt(px(k::DB_FORM_GAP_PX))
        .when(offer_tls_require, |row| {
            row.child(
                dialog_btn(
                    g,
                    k::ID_DB_USE_TLS_REQUIRE,
                    crate::i18n::t("Usar TLS: Exigir"),
                    None,
                    false,
                    true,
                    !connecting,
                )
                .h(px(k::TLS_BTN_HEIGHT_PX))
                .on_click(move |_, window, cx| {
                    w_tls.model.update(cx, |m, _| {
                        m.tls = db_introspect::TlsMode::Require;
                        m.reset_result();
                    });
                    w_tls.refresh(window, cx);
                }),
            )
        })
        .when(show_details_toggle, |row| {
            row.child(
                dialog_btn(
                    g,
                    k::ID_DB_ERROR_DETAILS_TOGGLE,
                    details_label,
                    None,
                    false,
                    false,
                    true,
                )
                .h(px(k::TLS_BTN_HEIGHT_PX))
                .on_click(move |_, _, cx| {
                    w_det.model.update(cx, |m, cx| {
                        m.toggle_error_details();
                        cx.notify();
                    });
                }),
            )
        })
}

/// Mensagem bruta do erro, em fonte mono e rolável.
pub(super) fn error_details(g: &Glass, raw: String) -> Stateful<Div> {
    div()
        .id(k::ID_DB_ERROR_DETAILS)
        .max_h(px(k::DB_ERROR_DETAILS_MAX_H_PX))
        .overflow_y_scroll()
        .mx(px(k::DB_FORM_PAD_X_PX))
        .mt(px(k::DB_FORM_GAP_PX))
        .px(px(k::DB_ERROR_DETAILS_PAD_X_PX))
        .py(px(k::DB_ERROR_DETAILS_PAD_Y_PX))
        .rounded(px(k::DB_STATUS_RADIUS_PX))
        .bg(g.input)
        .border_1()
        .border_color(g.edge)
        .font_family(FONT_MONO)
        .text_size(px(k::DB_ERROR_DETAILS_FONT_PX))
        .text_color(g.text_muted)
        .child(raw)
}

/// Aviso de nomes que já existem no modelo atual.
pub(super) fn conflicts_note(conflicts: String) -> Div {
    div()
        .px(px(k::DB_FORM_PAD_X_PX))
        .text_size(TEXT_XS)
        .text_color(rgb(crate::glass::DIAG_WARNING))
        .child(conflicts)
}

/// Lista rolável dos avisos da introspecção.
pub(super) fn warnings_list(warnings: &[String]) -> Stateful<Div> {
    let mut list = div()
        .id(k::ID_DB_WARNINGS)
        .flex()
        .flex_col()
        .max_h(px(k::DB_WARNINGS_MAX_H_PX))
        .overflow_y_scroll()
        .px(px(k::DB_FORM_PAD_X_PX))
        .pt(px(k::DB_FORM_GAP_PX))
        .text_size(TEXT_XS)
        .text_color(rgb(crate::glass::DIAG_WARNING));
    for w in warnings {
        list = list.child(w.clone());
    }
    list
}

/// Rodapé: testar à esquerda; cancelar, salvar, salvar como nova (edição), conectar e substituir/inserir à direita.
pub(super) fn footer(
    test_btn: Stateful<Div>,
    save_btn: Stateful<Div>,
    save_as_new_btn: Option<Stateful<Div>>,
    connect_btn: Stateful<Div>,
    apply: &ApplyButtons<'_>,
    replace_label: String,
) -> Div {
    // ações à direita quebram linha quando não cabem (ex.: "Substituir documento?" + Inserir)
    let actions = div()
        .flex()
        .flex_1()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(SP_SM)
        .child({
            let model = apply.model.clone();
            dialog_btn(
                apply.g,
                k::ID_DB_CANCEL,
                crate::i18n::t("Cancelar"),
                None,
                false,
                false,
                true,
            )
            .on_click(move |_, window, cx| {
                model.update(cx, |m, _| m.close());
                window.close_dialog(cx);
            })
        })
        .child(save_btn)
        .children(save_as_new_btn)
        // após conectar, Substituir/Inserir assumem o lugar de Conectar (cabem no rodapé)
        .when(!apply.can_apply, |d| d.child(connect_btn))
        .when(apply.can_apply, |d| {
            d.child(apply.button(k::ID_DB_REPLACE, replace_label, true, false))
                .child(apply.button(
                    k::ID_DB_INSERT,
                    crate::i18n::t("Inserir").to_string(),
                    false,
                    true,
                ))
        });
    div()
        .flex()
        .items_start()
        .gap(SP_SM)
        .px(px(k::DB_FORM_PAD_X_PX))
        .py(px(k::DB_FOOTER_PAD_Y_PX))
        .child(test_btn)
        .child(actions)
}
