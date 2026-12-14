//! Status do modal "Conectar ao banco…": faixa de status, ações do erro, detalhes, avisos e
//! botões do rodapé (testar, conectar, cancelar, substituir/inserir).

use super::super::*;
use super::ConnectWidgets;
use crate::connect_db::{ConnectModel, Status, introspect_blocking, parse_schemas, test_blocking};
use crate::constants as k;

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
        w.flush_string(window, cx);
        let params = w.model.read(cx).params(&w.password_text(cx));
        let filter = parse_schemas(&w.schemas.read(cx).value());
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
                        w.model.update(cx, |m, cx| {
                            m.finish(result);
                            cx.notify();
                        });
                        // conectou: a senha volta a ficar oculta
                        if !w.model.read(cx).revealed {
                            w.password.update(cx, |s, cx| {
                                s.set_masked(true, window, cx);
                            });
                            w.refresh(window, cx);
                        }
                        let model = w.model.read(cx);
                        if compare && model.can_apply() {
                            let (dbml, warnings) = (model.dbml.clone(), model.warnings.join("\n"));
                            let database = database_source(&params, filter);
                            shell_entity.update(cx, |s, cx| {
                                s.start_database_diff(&dbml, database, cx);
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

/// Rodapé: testar, cancelar, conectar e, com resultado aplicável, substituir/inserir.
pub(super) fn footer(
    test_btn: Stateful<Div>,
    connect_btn: Stateful<Div>,
    apply: &ApplyButtons<'_>,
    replace_label: String,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(SP_SM)
        .px(px(k::DB_FORM_PAD_X_PX))
        .py(px(k::DB_FOOTER_PAD_Y_PX))
        .child(test_btn)
        .child(div().flex_1())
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
        .child(connect_btn)
        .when(apply.can_apply, |d| {
            d.child(apply.button(k::ID_DB_REPLACE, replace_label, true, false))
                .child(apply.button(
                    k::ID_DB_INSERT,
                    crate::i18n::t("Inserir").to_string(),
                    false,
                    true,
                ))
        })
}
