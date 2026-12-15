//! Modal "Conectar ao banco…": banco em dropdown, connection string sincronizada com os campos
//! e senha oculta por padrão. A regra de sincronia mora em `connect_db::ConnectModel` (pura); aqui
//! ficam só os widgets e a ligação entre eles. A senha vive apenas no `InputState` do campo Senha.

mod form;
mod status;

use super::*;
use crate::connect_db::{ConnectModel, FormFields, Status};
use crate::constants as k;
use crate::saved_connections::{LastUnsavedConnection, new_connection_id, new_group};
use db_introspect::Dialect;
use db_introspect::saved::{SavedConnection, SavedConnections};
use std::rc::Rc;
use std::time::Duration;
use zeroize::Zeroizing;

/// Widgets do modal; clonável para os callbacks.
#[derive(Clone)]
pub(super) struct ConnectWidgets {
    model: Entity<ConnectModel>,
    /// Compara em vez de importar.
    compare: bool,
    name: Entity<InputState>,
    new_group: Entity<InputState>,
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
        let (ph, name_ph) = {
            let m = self.model.read(cx);
            (m.port_placeholder(), m.suggested_name())
        };
        self.port
            .update(cx, |s, cx| s.set_placeholder(ph, window, cx));
        let fallback = if name_ph.trim().is_empty() {
            crate::i18n::t("Nome").to_owned()
        } else {
            name_ph
        };
        self.name
            .update(cx, |s, cx| s.set_placeholder(fallback, window, cx));
    }

    /// Carrega uma conexão salva existente no formulário (usado pelo aviso "Abrir" de duplicata).
    pub(super) fn load_saved(
        &self,
        conn: &SavedConnection,
        keychain_available: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let compare = self.compare;
        self.model.update(cx, |m, cx| {
            *m = ConnectModel::from_saved(conn, compare, keychain_available);
            cx.notify();
        });
        self.name
            .update(cx, |s, cx| s.set_value(conn.name.clone(), window, cx));
        self.host
            .update(cx, |s, cx| s.set_value(conn.host.clone(), window, cx));
        self.port.update(cx, |s, cx| {
            s.set_value(
                conn.port.map_or_else(String::new, |p| p.to_string()),
                window,
                cx,
            );
        });
        self.database
            .update(cx, |s, cx| s.set_value(conn.database.clone(), window, cx));
        self.user
            .update(cx, |s, cx| s.set_value(conn.user.clone(), window, cx));
        self.path
            .update(cx, |s, cx| s.set_value(conn.path.clone(), window, cx));
        self.schemas
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.password
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.refresh(window, cx);
    }

    /// Salva a conexão atual (nova, atualização ou "Salvar como nova") sem exigir teste nem fechar.
    pub(super) fn save_connection(
        &self,
        shell_entity: &Entity<Shell>,
        save_as_new: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.flush_string(window, cx);
        let name_text = self.name.read(cx).value().to_string();
        self.model.update(cx, |m, _| m.name = name_text);
        self.commit_schema_text(window, cx);
        let schemas = self.model.read(cx).schemas.clone();
        let pw_text = self.password_text(cx);
        let st = self.model.read(cx).clone();
        let wants_pw = st.save_password && st.keychain_available && st.dialect != Dialect::Sqlite;
        let pw_opt = (wants_pw && !pw_text.is_empty()).then(|| Zeroizing::new(pw_text));

        let is_update = !save_as_new && st.editing_id.is_some();
        let target_id = if is_update {
            st.editing_id.clone().unwrap_or_else(new_connection_id)
        } else {
            new_connection_id()
        };

        let Ok(conn) = st.to_saved_connection(
            target_id.clone(),
            schemas,
            wants_pw && (pw_opt.is_some() || is_update),
        ) else {
            return;
        };

        let mut group_label = crate::i18n::t("Sem grupo").to_owned();
        let next_rev = if is_update { st.editing_rev + 1 } else { 0 };
        shell_entity.update(cx, |s, cx| {
            if let Some(ctrl) = s.connections.controller.as_mut() {
                if let Some(gid) = &conn.group
                    && let Some(g) = ctrl
                        .state()
                        .connections
                        .groups
                        .iter()
                        .find(|g| g.id == *gid)
                {
                    group_label.clone_from(&g.name);
                }
                if is_update {
                    if let Some(prev) = ctrl.state().connection(&target_id).cloned() {
                        let _ = ctrl.update_connection(&prev, conn, pw_opt);
                    } else {
                        let _ = ctrl.add_connection(conn, pw_opt);
                    }
                } else {
                    let _ = ctrl.add_connection(conn, pw_opt);
                }
            }
            cx.notify();
        });

        self.model.update(cx, |m, cx| {
            m.mark_saved(target_id, next_rev, &group_label);
            cx.notify();
        });
    }

    /// Texto pendente no campo Schemas vira chip (ao salvar/conectar sem apertar Enter).
    fn commit_schema_text(&self, window: &mut Window, cx: &mut App) {
        let text = self.schemas.read(cx).value().to_string();
        let added = self.model.update(cx, |m, cx| {
            cx.notify();
            m.add_schema_text(&text)
        });
        if added {
            self.schemas
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
    }

    /// Enter no campo Schemas: alterna o item destacado ou transforma o texto em chip.
    fn schema_enter(&self, window: &mut Window, cx: &mut App) {
        let text = self.schemas.read(cx).value().to_string();
        let clear = self.model.update(cx, |m, cx| {
            cx.notify();
            m.commit_schema_input(&text)
        });
        if clear && !text.is_empty() {
            self.schemas
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
    }

    /// Texto do campo Schemas mudou: a vírgula fecha um chip; o resto filtra o dropdown.
    fn schema_text_changed(&self, window: &mut Window, cx: &mut App) {
        let text = self.schemas.read(cx).value().to_string();
        if let Some((done, rest)) = text.rsplit_once(',') {
            let rest = rest.trim_start().to_owned();
            self.model.update(cx, |m, _| {
                m.add_schema_text(done);
            });
            self.schemas
                .update(cx, |s, cx| s.set_value(rest, window, cx));
        }
        self.model.update(cx, |m, cx| {
            m.schema_query_changed();
            cx.notify();
        });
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
                .update(cx, |s, cx| s.set_value(pw.expose().to_owned(), window, cx));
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

/// Aviso inicial ao abrir o diálogo para uma conexão salva (D5, ticket 12, senha recusada).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::shell) enum SavedOpenNotice {
    None,
    PasswordMissing,
    TargetChanged,
    PasswordRejected,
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
        if !self.can_reimport_or_compare_drift() {
            if self.is_collab_guest() {
                window.push_notification(
                    crate::i18n::t("Na sala ao vivo, só o Host compara com o banco"),
                    cx,
                );
            }
            return;
        }
        self.open_connect_dialog(true, window, cx);
    }

    pub(super) fn open_connect_dialog(
        &mut self,
        compare: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keychain_available = self.connections.keychain_available;
        let model = cx.new(|_| ConnectModel {
            compare,
            keychain_available,
            ..ConnectModel::new(Dialect::Postgres)
        });
        self.open_connect_dialog_with_model(&model, false, false, window, cx);
    }

    pub(super) fn open_connect_dialog_for_saved(
        &mut self,
        conn: &SavedConnection,
        compare: bool,
        notice: SavedOpenNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keychain_available = self.connections.keychain_available;
        let focus_password = notice != SavedOpenNotice::None;
        let model = cx.new(|_| {
            let mut m = ConnectModel::from_saved(conn, compare, keychain_available);
            m.password_missing_notice = notice == SavedOpenNotice::PasswordMissing;
            m.target_changed_notice = notice == SavedOpenNotice::TargetChanged;
            m.password_rejected = notice == SavedOpenNotice::PasswordRejected;
            if matches!(
                notice,
                SavedOpenNotice::PasswordMissing | SavedOpenNotice::TargetChanged
            ) {
                m.save_password = false;
            }
            m
        });
        self.open_connect_dialog_with_model(&model, false, focus_password, window, cx);
    }

    pub(super) fn open_connect_dialog_for_unsaved(
        &mut self,
        unsaved: LastUnsavedConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keychain_available = self.connections.keychain_available;
        let model = cx.new(|_| ConnectModel {
            schemas: unsaved.schemas,
            ..ConnectModel::from_unsaved_params(&unsaved.params, keychain_available)
        });
        self.open_connect_dialog_with_model(&model, true, false, window, cx);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Modal initialization wiring inputs and subscriptions cleanly in one place."
    )]
    fn open_connect_dialog_with_model(
        &mut self,
        model: &Entity<ConnectModel>,
        focus_name: bool,
        focus_password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let init = model.read(cx).clone();
        let compare = init.compare;
        let input = |window: &mut Window, cx: &mut Context<Self>, ph: &str, initial: &str| {
            let ph = SharedString::from(ph.to_owned());
            let initial = initial.to_owned();
            cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(ph);
                if !initial.is_empty() {
                    s.set_value(initial, window, cx);
                }
                s
            })
        };
        let default_port = init.port_placeholder();
        let suggested = init.suggested_name();
        let name_ph = if suggested.trim().is_empty() {
            crate::i18n::t("Nome").to_owned()
        } else {
            suggested
        };
        let w = ConnectWidgets {
            model: model.clone(),
            compare,
            name: input(window, cx, &name_ph, &init.name),
            new_group: input(window, cx, crate::i18n::t("Nome do grupo"), ""),
            host: input(window, cx, "localhost", &init.fields.host),
            port: input(window, cx, &default_port, &init.fields.port),
            database: input(
                window,
                cx,
                crate::i18n::t("nome do banco"),
                &init.fields.database,
            ),
            user: input(window, cx, crate::i18n::t("usuário"), &init.fields.user),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(crate::i18n::t("senha"))
                    .masked(true)
            }),
            path: input(window, cx, "/path/to/database.sqlite", &init.fields.path),
            schemas: input(
                window,
                cx,
                crate::i18n::t("todos os schemas (ou: public, sales)"),
                "",
            ),
            conn: input(
                window,
                cx,
                crate::i18n::t("postgres://usuário:senha@host:5432/banco"),
                "",
            ),
        };
        w.refresh(window, cx);
        self.connect_dialog = Some(w.handles());

        // assinaturas presas ao modal: somem (e soltam o model) quando ele fecha
        let mut subs = Vec::new();
        {
            let w_name = w.clone();
            subs.push(cx.subscribe_in(
                &w.name.clone(),
                window,
                move |_, ed, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let val = ed.read(cx).value().to_string();
                        w_name.model.update(cx, |m, cx| {
                            m.name = val;
                            cx.notify();
                        });
                    }
                },
            ));
        }
        {
            let w_grp = w.clone();
            let shell_e = cx.entity();
            subs.push(cx.subscribe_in(
                &w.new_group.clone(),
                window,
                move |_, ed, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        let name = ed.read(cx).value().trim().to_owned();
                        if !name.is_empty() {
                            let grp = new_group(name);
                            let gid = grp.id.clone();
                            shell_e.update(cx, |s, cx| {
                                if let Some(ctrl) = s.connections.controller.as_mut() {
                                    let _ = ctrl.add_group(grp);
                                }
                                cx.notify();
                            });
                            w_grp.model.update(cx, |m, cx| {
                                m.group_id = Some(gid);
                                m.creating_group = false;
                                cx.notify();
                            });
                            ed.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                        }
                    }
                },
            ));
        }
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
                &w.schemas.clone(),
                window,
                move |_, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => w.schema_text_changed(window, cx),
                    InputEvent::PressEnter { .. } => w.schema_enter(window, cx),
                    InputEvent::Focus => w.model.update(cx, |m, cx| {
                        m.open_schema_menu();
                        cx.notify();
                    }),
                    InputEvent::Blur => w.model.update(cx, |m, cx| {
                        m.close_schema_menu();
                        cx.notify();
                    }),
                },
            ));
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
        let has_existing = self.has_doc_content(cx);
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        let focus_target = if focus_password {
            Some(w.password.clone())
        } else if focus_name {
            Some(w.name.clone())
        } else {
            None
        };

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
        if let Some(target) = focus_target {
            window.defer(cx, move |window, cx| {
                let handle = target.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            });
        }
    }
}

/// Corpo do modal: cabeçalho, formulário, status, detalhes do erro, avisos e rodapé.
#[expect(
    clippy::too_many_lines,
    reason = "Declarative GPUI dialog body wiring actions, form, notices, and footer."
)]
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

    let saved_snapshot: SavedConnections = shell_entity
        .read(cx)
        .connections
        .controller
        .as_ref()
        .map(|c| c.state().connections.clone())
        .unwrap_or_default();
    let duplicate = st.duplicate_in(&saved_snapshot).cloned();
    let name_clash = st.has_name_clash_in(&saved_snapshot);
    let weak_tls = st.needs_weak_tls_warning();
    let status_line = status::status_line(&st, failed_hint);
    let form = form::render_form(
        w,
        &st,
        &saved_snapshot,
        g,
        menu_focus,
        connecting,
        duplicate,
        name_clash,
        weak_tls,
        &w.schemas.read(cx).value(),
    );

    let save_btn = status::save_btn(w, shell_entity, g, &st, connecting);
    let save_as_new_btn = st
        .is_edit_mode()
        .then(|| status::save_as_new_btn(w, shell_entity, g, connecting));

    let toggle_w = w.clone();
    let save_w = w.clone();
    let save_shell = shell_entity.clone();
    let save_new_w = w.clone();
    let save_new_shell = shell_entity.clone();
    let conn_w = w.clone();
    let conn_shell = shell_entity.clone();
    let title = st.dialog_title();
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
        .on_action(move |_: &SaveConnectionInDialog, window, cx| {
            save_w.save_connection(&save_shell, false, window, cx);
        })
        .on_action(move |_: &SaveConnectionAsNewInDialog, window, cx| {
            save_new_w.save_connection(&save_new_shell, true, window, cx);
        })
        .on_action(move |_: &ConnectInDialog, window, cx| {
            if conn_w.model.read(cx).status != Status::Connecting {
                status::trigger_connect(&conn_w, &conn_shell, false, window, cx);
            }
        })
        .child(dialog_header(
            g,
            title,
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
        .child(status::footer(
            test_btn,
            save_btn,
            save_as_new_btn,
            connect_btn,
            &apply,
            replace_label,
        ))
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
