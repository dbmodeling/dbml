//! Modal "Conectar ao banco…": banco em dropdown, connection string sincronizada com os campos
//! e senha oculta por padrão. A regra de sincronia mora em `connect_db::ConnectModel` (pura); aqui
//! ficam só os widgets e a ligação entre eles. A senha vive apenas no `InputState` do campo Senha.

mod form;
mod status;

use super::*;
use crate::connect_db::{ConnectModel, FormFields, Status};
use crate::constants as k;
use db_introspect::Dialect;
use std::rc::Rc;
use std::time::Duration;

/// Widgets do modal; clonável para os callbacks.
#[derive(Clone)]
pub(super) struct ConnectWidgets {
    model: Entity<ConnectModel>,
    /// Compara em vez de importar.
    compare: bool,
    host: Entity<InputState>,
    port: Entity<InputState>,
    database: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    path: Entity<InputState>,
    schemas: Entity<InputState>,
    conn: Entity<InputState>,
}

/// O que o `Shell` guarda do modal aberto (referências fracas: fechar o modal as solta), para a
/// paleta saber que ele está aberto e o atalho global alcançar a senha.
pub(super) struct ConnectHandles {
    model: WeakEntity<ConnectModel>,
    password: WeakEntity<InputState>,
    conn: WeakEntity<InputState>,
}

impl ConnectHandles {
    pub(super) fn is_open(&self) -> bool {
        self.model.upgrade().is_some()
    }
}

/// Alterna mostrar/ocultar: um só estado para o campo Senha e para a string montada.
fn toggle_reveal(
    model: &Entity<ConnectModel>,
    password: &Entity<InputState>,
    conn: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) {
    let pw = password.read(cx).value().to_string();
    let (revealed, shown) = model.update(cx, |m, cx| {
        m.toggle_reveal();
        cx.notify();
        (
            m.revealed,
            m.url_error.is_none().then(|| m.display_url(&pw)),
        )
    });
    password.update(cx, |s, cx| s.set_masked(!revealed, window, cx));
    // com erro pendente, o texto do campo é o do usuário: não reescrever
    if let Some(shown) = shown {
        conn.update(cx, |s, cx| s.set_value(shown, window, cx));
    }
}

impl ConnectWidgets {
    fn handles(&self) -> ConnectHandles {
        ConnectHandles {
            model: self.model.downgrade(),
            password: self.password.downgrade(),
            conn: self.conn.downgrade(),
        }
    }

    fn password_text(&self, cx: &App) -> String {
        self.password.read(cx).value().to_string()
    }

    fn read_fields(&self, cx: &App) -> FormFields {
        let v = |e: &Entity<InputState>| e.read(cx).value().to_string();
        FormFields {
            host: v(&self.host),
            port: v(&self.port),
            database: v(&self.database),
            user: v(&self.user),
            path: v(&self.path),
        }
    }

    fn show_string(&self, shown: String, window: &mut Window, cx: &mut App) {
        self.conn.update(cx, |s, cx| s.set_value(shown, window, cx));
    }

    fn sync_port_placeholder(&self, window: &mut Window, cx: &mut App) {
        let ph = self.model.read(cx).port_placeholder();
        self.port
            .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
    }

    /// Um campo mudou: a string é reescrita a partir dos campos.
    fn field_edited(&self, window: &mut Window, cx: &mut App) {
        let (fields, pw) = (self.read_fields(cx), self.password_text(cx));
        let shown = self.model.update(cx, |m, cx| {
            cx.notify();
            m.edit_fields(fields, &pw)
        });
        self.show_string(shown, window, cx);
    }

    /// Banco, TLS ou certificado mudou: reescreve a string com os campos atuais.
    fn refresh(&self, window: &mut Window, cx: &mut App) {
        let pw = self.password_text(cx);
        let shown = self.model.update(cx, |m, cx| {
            cx.notify();
            m.refresh_url(&pw)
        });
        self.show_string(shown, window, cx);
        self.sync_port_placeholder(window, cx);
    }

    fn select_engine(&self, dialect: Dialect, window: &mut Window, cx: &mut App) {
        self.model.update(cx, |m, _| m.set_dialect(dialect));
        self.password
            .update(cx, |s, cx| s.set_masked(true, window, cx));
        self.refresh(window, cx);
    }

    /// Lê a string digitada e, se válida, preenche os campos (sem reescrever a string).
    fn apply_string(&self, window: &mut Window, cx: &mut App) {
        let text = self.conn.read(cx).value().to_string();
        let result = self.model.update(cx, |m, cx| {
            cx.notify();
            m.edit_string(&text)
        });
        let Ok(applied) = result else {
            return;
        };
        let f = self.model.read(cx).fields.clone();
        for (field, value) in [
            (&self.host, f.host),
            (&self.port, f.port),
            (&self.database, f.database),
            (&self.user, f.user),
            (&self.path, f.path),
        ] {
            if field.read(cx).value().as_ref() != value {
                field.update(cx, |s, cx| s.set_value(value, window, cx));
            }
        }
        if let Some(pw) = applied.password {
            self.password
                .update(cx, |s, cx| s.set_value(pw, window, cx));
        }
        self.sync_port_placeholder(window, cx);
    }

    /// Tecla na string: lê depois de uma pausa curta, só se nada mais foi digitado.
    fn string_edited(&self, window: &mut Window, cx: &mut App) {
        let seq = self.model.update(cx, |m, _| {
            m.string_edit_seq += 1;
            m.string_edit_seq
        });
        let this = self.clone();
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(k::CONN_STRING_DEBOUNCE_MS))
                    .await;
                cx.update(|window, cx| {
                    if this.model.read(cx).string_edit_seq == seq {
                        this.apply_string(window, cx);
                    }
                })
                .ok();
            })
            .detach();
    }

    /// Antes de conectar, aplica uma edição da string ainda no debounce.
    fn flush_string(&self, window: &mut Window, cx: &mut App) {
        let pending = {
            let m = self.model.read(cx);
            m.origin == crate::connect_db::EditOrigin::String && m.url_error.is_none()
        };
        if pending {
            self.model.update(cx, |m, _| m.string_edit_seq += 1);
            self.apply_string(window, cx);
        }
    }
}

impl Shell {
    pub(super) fn connect_dialog_open(&self) -> bool {
        self.connect_dialog
            .as_ref()
            .is_some_and(ConnectHandles::is_open)
    }

    /// "Mostrar/ocultar senha" vindo da paleta ou do atalho quando o foco não está no modal.
    pub(super) fn toggle_password_visibility(
        &mut self,
        _: &TogglePasswordVisibility,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(h) = self.connect_dialog.as_ref() else {
            return;
        };
        if let (Some(model), Some(password), Some(conn)) =
            (h.model.upgrade(), h.password.upgrade(), h.conn.upgrade())
        {
            toggle_reveal(&model, &password, &conn, window, cx);
        }
    }

    /// "Connect to Database…": lê o catálogo de um banco (somente leitura) e gera o DBML.
    pub(super) fn connect_database(
        &mut self,
        _: &ConnectDatabase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_connect_dialog(false, window, cx);
    }

    /// "Comparar com banco de dados…": o mesmo modal, mas o catálogo vira a base do modo Comparar.
    pub(super) fn compare_database(
        &mut self,
        _: &CompareDatabase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.doc().is_some() {
            self.open_connect_dialog(true, window, cx);
        }
    }

    fn open_connect_dialog(&mut self, compare: bool, window: &mut Window, cx: &mut Context<Self>) {
        let model = cx.new(|_| ConnectModel {
            compare,
            ..ConnectModel::new(Dialect::Postgres)
        });
        let input = |window: &mut Window, cx: &mut Context<Self>, ph: &str| {
            let ph = SharedString::from(ph.to_owned());
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let default_port = model.read(cx).port_placeholder();
        let w = ConnectWidgets {
            model: model.clone(),
            compare,
            host: input(window, cx, "localhost"),
            port: input(window, cx, &default_port),
            database: input(window, cx, crate::i18n::t("nome do banco")),
            user: input(window, cx, crate::i18n::t("usuário")),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(crate::i18n::t("senha"))
                    .masked(true)
            }),
            path: input(window, cx, "/path/to/database.sqlite"),
            schemas: input(
                window,
                cx,
                crate::i18n::t("todos os schemas (ou: public, sales)"),
            ),
            conn: input(
                window,
                cx,
                crate::i18n::t("postgres://usuário:senha@host:5432/banco"),
            ),
        };
        w.refresh(window, cx);
        self.connect_dialog = Some(w.handles());

        // assinaturas presas ao modal: somem (e soltam o model) quando ele fecha
        let mut subs = Vec::new();
        for field in [&w.host, &w.port, &w.database, &w.user, &w.password, &w.path] {
            let w = w.clone();
            subs.push(
                cx.subscribe_in(field, window, move |_, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        w.field_edited(window, cx);
                    }
                }),
            );
        }
        {
            let w = w.clone();
            subs.push(cx.subscribe_in(
                &w.conn.clone(),
                window,
                move |_, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        w.string_edited(window, cx);
                    }
                },
            ));
        }
        let subs = Rc::new(subs);
        let menu_focus = cx.focus_handle();

        let shell_entity = cx.entity();
        let has_existing = self
            .doc()
            .is_some_and(|d| !d.editor.read(cx).value().trim().is_empty());
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);

        window.open_dialog(cx, move |dialog, _, _| {
            let _keep_alive = &subs;
            let w = w.clone();
            let shell_entity = shell_entity.clone();
            let menu_focus = menu_focus.clone();
            dialog_bare(dialog, &g, k::DB_DIALOG_W_PX)
                .margin_top(px(k::DB_DIALOG_TOP_PX))
                .content(move |content, _, cx| {
                    content.child(render_connect_body(
                        &w,
                        &g,
                        &shell_entity,
                        &menu_focus,
                        has_existing,
                        cx,
                    ))
                })
        });
    }
}

/// Corpo do modal: cabeçalho, formulário, status, detalhes do erro, avisos e rodapé.
fn render_connect_body(
    w: &ConnectWidgets,
    g: &Glass,
    shell_entity: &Entity<Shell>,
    menu_focus: &FocusHandle,
    has_existing: bool,
    cx: &mut App,
) -> Div {
    let model = w.model.clone();
    let st = model.read(cx).clone();
    let is_file = st.dialect == Dialect::Sqlite;
    let connecting = st.status == Status::Connecting;

    let connect_btn = status::action_btn(w, shell_entity, g, k::ID_DB_CONNECT, false, connecting);
    let test_btn = status::action_btn(w, shell_entity, g, k::ID_DB_TEST, true, connecting);

    let can_apply = st.can_apply() && !st.compare;
    let conflicts = if st.compare {
        String::new()
    } else {
        shell_entity.read(cx).import_conflicts(&st.dbml, cx)
    };
    let apply = status::ApplyButtons {
        g,
        model: &model,
        shell_entity,
        can_apply,
        no_conflicts: conflicts.is_empty(),
        has_existing,
    };
    let replace_label = if st.confirm_replace {
        crate::i18n::t("Confirmar substituição?").to_string()
    } else {
        crate::i18n::t("Substituir").to_string()
    };

    let is_failed = matches!(st.status, Status::Failed(_));
    let failed_raw = match &st.status {
        Status::Failed(msg) => Some(msg.clone()),
        _ => None,
    };
    let failed_hint = failed_raw
        .as_deref()
        .map(|msg| crate::i18n::t(connection_hint(msg, is_file)));
    let show_details_toggle = failed_raw
        .as_deref()
        .zip(failed_hint)
        .is_some_and(|(raw, hint)| !raw.trim().is_empty() && raw.trim() != hint);
    let offer_tls_require = !is_file
        && st.tls != db_introspect::TlsMode::Require
        && failed_raw.as_deref().is_some_and(is_tls_cert_error);

    let status_line = status::status_line(&st, failed_hint);
    let form = form::render_form(w, &st, g, menu_focus, connecting);

    let toggle_w = w.clone();
    div()
        .flex()
        .flex_col()
        .w_full()
        .key_context(actions::CONNECT_DB)
        .on_action(move |_: &TogglePasswordVisibility, window, cx| {
            toggle_reveal(
                &toggle_w.model,
                &toggle_w.password,
                &toggle_w.conn,
                window,
                cx,
            );
        })
        .child(dialog_header(
            g,
            crate::i18n::t(if st.compare {
                "Comparar com banco de dados"
            } else {
                "Conectar ao banco"
            }),
            crate::i18n::t(if st.compare {
                "Mostra o que difere entre o modelo e o banco. Somente leitura no banco."
            } else {
                "Faça a engenharia reversa de um esquema existente para DBML."
            }),
        ))
        .child(form)
        .child(status::status_banner(g, is_failed, status_line))
        .when(show_details_toggle || offer_tls_require, |d| {
            d.child(status::error_actions(
                w,
                g,
                &st,
                show_details_toggle,
                offer_tls_require,
                connecting,
            ))
        })
        .when(st.show_error_details, |d| {
            if let Some(raw) = failed_raw.clone() {
                d.child(status::error_details(g, raw))
            } else {
                d
            }
        })
        .when(!conflicts.is_empty(), |d| {
            d.child(status::conflicts_note(conflicts.clone()))
        })
        .when(!st.warnings.is_empty(), |d| {
            d.child(status::warnings_list(&st.warnings))
        })
        .child(status::footer(test_btn, connect_btn, &apply, replace_label))
}

pub(super) fn is_tls_cert_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "invalid peer certificate",
        "unknownissuer",
        "unknown issuer",
        "certificate",
        "self-signed",
        "self signed",
        "notvalidforname",
        "badcertificate",
        "webpki",
        "tls",
        "ssl",
        "handshake",
    ]
    .iter()
    .any(|reason| lower.contains(reason))
}

pub(super) fn connection_hint(message: &str, sqlite: bool) -> &'static str {
    let empty = "Conectado, mas nenhuma tabela foi encontrada. Verifique o banco e o schema.";
    if message == crate::i18n::t(empty) {
        return empty;
    }
    let lower = message.to_ascii_lowercase();
    if [
        "authenticat",
        "login failed",
        "access denied for user",
        "password",
        "28p01",
        "18456",
    ]
    .iter()
    .any(|reason| lower.contains(reason))
    {
        "O banco recusou a autenticação. Confira o usuário e a senha."
    } else if [
        "timeout",
        "timed out",
        "time out",
        "connection refused",
        "could not resolve",
        "network is unreachable",
        "no route to host",
        "name or service not known",
        "failed to lookup",
        "host unreachable",
    ]
    .iter()
    .any(|reason| lower.contains(reason))
    {
        "O banco não respondeu. Confira o host, a porta e se o serviço está rodando."
    } else if lower.contains("could not read the catalog") {
        "Não foi possível ler o esquema. Verifique as permissões de leitura do catálogo."
    } else if !sqlite && is_tls_cert_error(message) {
        "O certificado TLS do servidor não pôde ser verificado (comum em AWS RDS, GCP Cloud SQL, Azure e Supabase). Mude TLS para Exigir e tente novamente."
    } else if sqlite {
        "Não foi possível abrir o banco SQLite. Confira o caminho e as permissões do arquivo."
    } else {
        "Não foi possível conectar. Confira os dados da conexão e tente novamente."
    }
}
