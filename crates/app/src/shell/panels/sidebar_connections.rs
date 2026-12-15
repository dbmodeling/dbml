//! Painel lateral **Conexões** (tickets 06, 07, 14, 20): lista plana ou agrupada de conexões
//! salvas, busca, renomear inline, mover para grupo (menu + arrastar e soltar), undo com toast de
//! 8 s, toast pós-conexão de 10 s, aviso inline de TLS fraco e "Conectar a…" na paleta.
//!
//! ## Acessibilidade (ticket 06)
//! O `gpui-component` atual (=0.8.0) não expõe papéis `tree`/`treeitem` com `aria-level` e
//! `aria-expanded` para leitores de tela no Linux/Windows/macOS; por isso o painel monta cada
//! linha diretamente com `Role::Region`, `Role::Button` e `aria_label` descritivo (nome + alvo +
//! estado), mantendo navegação por teclado (F2, Enter, Esc, Shift+F10, setas ←/→ nos grupos).

use super::*;
use crate::connect_db::{ConnectModel, introspect_blocking};
use crate::constants as k;
use crate::saved_connections::{
    DocumentOrigin, LastUnsavedConnection, OriginStatus, PanelListing, PanelToast, PanelToastKind,
    ResolvedSecret, SavedConnectionsController, build_panel_listing, connect_picker_detail,
    format_secondary_line, masked_connection_url, matches_connect_picker, needs_weak_tls_warning,
    new_connection_id, new_group, resolve_saved_password, reveal_file_in_os,
};
use db_introspect::Dialect;
use db_introspect::saved::{ConnectionId, GroupId, SavedConnection, suggest_name};
use gpui_kit::component::menu::PopupMenuItem;
use std::time::Duration;

/// Payload de arrastar e soltar de uma conexão salva entre grupos no painel.
#[derive(Clone)]
struct ConnectionDrag {
    id: ConnectionId,
    name: String,
    rev: u64,
}

/// Elemento fantasma exibido durante o arrasto de uma conexão salva.
struct ConnectionDragPreview {
    name: String,
}

impl Render for ConnectionDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(rgb(0x27272a))
            .text_size(px(12.))
            .text_color(gpui_kit::white())
            .child(self.name.clone())
    }
}

/// Estado de UI do painel Conexões mantido no [`Shell`].
pub(in crate::shell) struct ConnectionsUiState {
    pub(in crate::shell) controller: Option<SavedConnectionsController>,
    pub(in crate::shell) focus: FocusHandle,
    pub(in crate::shell) keychain_available: bool,
    pub(in crate::shell) search_open: bool,
    pub(in crate::shell) search_input: Option<(Entity<InputState>, Subscription)>,
    pub(in crate::shell) rename_input: Option<(Entity<InputState>, Subscription)>,
    pub(in crate::shell) renaming_group: Option<(GroupId, u64)>,
    pub(in crate::shell) new_group_input: Option<(Entity<InputState>, Subscription)>,
    pub(in crate::shell) weak_tls_pending: Option<(ConnectionId, bool)>,
    pub(in crate::shell) toast: Option<PanelToast>,
    pub(in crate::shell) toast_seq: u64,
    pub(in crate::shell) last_unsaved: Option<LastUnsavedConnection>,
    pub(in crate::shell) connect_picker: Entity<CommandState>,
    pub(in crate::shell) poll_task: Option<Task<()>>,
}

impl ConnectionsUiState {
    pub(in crate::shell) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let secret_store: std::sync::Arc<dyn db_introspect::saved::SecretStore> =
            std::sync::Arc::new(db_introspect::saved::KeyringStore::new());
        let controller = db_introspect::saved::store::connections_file_path().and_then(|path| {
            SavedConnectionsController::new(path, std::sync::Arc::clone(&secret_store))
                .ok()
                .map(|mut ctrl| {
                    let _ = ctrl.reload();
                    ctrl
                })
        });
        Self {
            controller,
            focus: cx.focus_handle(),
            keychain_available: true,
            search_open: false,
            search_input: None,
            rename_input: None,
            renaming_group: None,
            new_group_input: None,
            weak_tls_pending: None,
            toast: None,
            toast_seq: 0,
            last_unsaved: None,
            connect_picker: cx.new(|cx| CommandState::new(window, cx)),
            poll_task: None,
        }
    }

    pub(in crate::shell) fn next_toast_id(&mut self) -> u64 {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        self.toast_seq
    }
}

fn dialect_short(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Postgres => "PG",
        Dialect::Mysql => "MY",
        Dialect::SqlServer => "MS",
        Dialect::Sqlite => "SQ",
        Dialect::Oracle => "OR",
    }
}

impl Shell {
    /// Inicia a sonda única do cofre em segundo plano e o loop leve de drenagem de eventos/toasts.
    pub(in crate::shell) fn spawn_connections_poll(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let store = self
            .connections
            .controller
            .as_ref()
            .map(SavedConnectionsController::secret_store);
        let bg = cx.background_executor().clone();
        if let Some(store) = store {
            cx.spawn_in(window, async move |this, cx| {
                let available = bg.spawn(async move { store.available() }).await;
                let _ = this.update_in(cx, |this, _, cx| {
                    this.connections.keychain_available = available;
                    cx.notify();
                });
            })
            .detach();
        }

        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let tick = Duration::from_millis(k::SAVED_CONN_POLL_MS);
            loop {
                bg.timer(tick).await;
                let alive = this.update_in(cx, |this, window, cx| {
                    let mut changed = false;
                    if let Some(ctrl) = this.connections.controller.as_mut() {
                        let events = ctrl.drain_events();
                        if !events.is_empty() {
                            changed = true;
                        }
                        if ctrl.state_mut().take_conflict().is_some() {
                            window.push_notification(
                                crate::i18n::t(k::SAVED_CONNECTIONS_CONFLICT_PT),
                                cx,
                            );
                        }
                    }
                    if let Some(toast) = this.connections.toast.as_mut()
                        && toast.tick(tick)
                    {
                        this.connections.toast = None;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        })
    }

    /// Recarrega `connections.json` do disco (chamado ao abrir o painel ou ao ganhar foco).
    pub(in crate::shell) fn reload_saved_connections(&mut self) {
        if let Some(ctrl) = self.connections.controller.as_mut() {
            let _ = ctrl.reload();
        }
    }

    pub(in crate::shell) fn show_connections(
        &mut self,
        _: &ShowConnections,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_saved_connections();
        self.show_pane(Pane::Connections, cx);
    }

    pub(in crate::shell) fn focus_connections_search(
        &mut self,
        _: &FocusConnectionsSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane = Pane::Connections;
        self.sidebar_open = true;
        self.editor_open = false;
        self.open_connections_search(window, cx);
    }

    pub(in crate::shell) fn open_connections_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connections.search_open = true;
        if let Some((input, _)) = &self.connections.search_input {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            cx.notify();
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("Buscar conexões"))
        });
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Shell, ed, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    let q = ed.read(cx).value().to_string();
                    if let Some(ctrl) = this.connections.controller.as_mut() {
                        ctrl.state_mut().set_search_query(q);
                    }
                    cx.notify();
                }
            },
        );
        self.connections.search_input = Some((input, sub));
        cx.notify();
    }

    pub(in crate::shell) fn close_connections_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connections.search_open = false;
        self.connections.search_input = None;
        if let Some(ctrl) = self.connections.controller.as_mut() {
            ctrl.state_mut().set_search_query("");
        }
        window.focus(&self.connections.focus, cx);
        cx.notify();
    }

    pub(in crate::shell) fn start_new_connection_group(
        &mut self,
        _: &NewConnectionGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane = Pane::Connections;
        self.sidebar_open = true;
        self.editor_open = false;
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("Nome do grupo"))
        });
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Shell, ed, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => {
                    let name = ed.read(cx).value().trim().to_owned();
                    this.connections.new_group_input = None;
                    if !name.is_empty()
                        && let Some(ctrl) = this.connections.controller.as_mut()
                    {
                        let _ = ctrl.add_group(new_group(name));
                    }
                    window.focus(&this.connections.focus, cx);
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.connections.new_group_input = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self.connections.new_group_input = Some((input, sub));
        cx.notify();
    }

    pub(in crate::shell) fn begin_rename_connection(
        &mut self,
        id: ConnectionId,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connections.renaming_group = None;
        if let Some(ctrl) = self.connections.controller.as_mut() {
            ctrl.state_mut().begin_rename(id, current_name.clone());
        }
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(current_name, window, cx);
            s
        });
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Shell, ed, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let draft = ed.read(cx).value().to_string();
                    if let Some(ctrl) = this.connections.controller.as_mut() {
                        ctrl.state_mut().update_rename_draft(draft);
                    }
                }
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_inline_rename(window, cx);
                }
                InputEvent::Focus => {}
            },
        );
        self.connections.rename_input = Some((input, sub));
        cx.notify();
    }

    pub(in crate::shell) fn begin_rename_group(
        &mut self,
        id: GroupId,
        rev: u64,
        current_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ctrl) = self.connections.controller.as_mut() {
            ctrl.state_mut().cancel_rename();
        }
        self.connections.renaming_group = Some((id, rev));
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(current_name, window, cx);
            s
        });
        let handle = input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Shell, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_inline_rename(window, cx);
                }
                InputEvent::Change | InputEvent::Focus => {}
            },
        );
        self.connections.rename_input = Some((input, sub));
        cx.notify();
    }

    fn commit_inline_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.connections.rename_input.take() else {
            return;
        };
        let next_name = input.read(cx).value().trim().to_owned();
        if let Some((gid, rev)) = self.connections.renaming_group.take() {
            if !next_name.is_empty()
                && let Some(ctrl) = self.connections.controller.as_mut()
            {
                let _ = ctrl.rename_group(gid, next_name, rev);
            }
            window.focus(&self.connections.focus, cx);
            cx.notify();
            return;
        }
        if let Some(ctrl) = self.connections.controller.as_mut() {
            let target = ctrl.state().renaming.clone();
            ctrl.state_mut().cancel_rename();
            if let Some((cid, _)) = target
                && !next_name.is_empty()
                && let Some(conn) = ctrl.state().connection(&cid).cloned()
                && conn.name != next_name
            {
                let _ = ctrl.rename_connection(cid, next_name, conn.rev);
            }
        }
        window.focus(&self.connections.focus, cx);
        cx.notify();
    }

    fn cancel_inline_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connections.rename_input = None;
        self.connections.renaming_group = None;
        if let Some(ctrl) = self.connections.controller.as_mut() {
            ctrl.state_mut().cancel_rename();
        }
        window.focus(&self.connections.focus, cx);
        cx.notify();
    }

    pub(in crate::shell) fn show_connections_undo_toast(
        &mut self,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let id = self.connections.next_toast_id();
        self.connections.toast = Some(PanelToast::undo(id, message));
        cx.notify();
    }

    pub(in crate::shell) fn show_post_connect_toast(
        &mut self,
        unsaved: LastUnsavedConnection,
        cx: &mut Context<Self>,
    ) {
        self.connections.last_unsaved = Some(unsaved.clone());
        let id = self.connections.next_toast_id();
        self.connections.toast = Some(PanelToast::post_connect(id, unsaved));
        cx.notify();
    }

    pub(in crate::shell) fn trigger_connections_undo(&mut self, cx: &mut Context<Self>) {
        if let Some(ctrl) = self.connections.controller.as_mut() {
            let _ = ctrl.undo();
        }
        self.connections.toast = None;
        cx.notify();
    }

    pub(in crate::shell) fn connections_panel_focused(&self, window: &Window, cx: &App) -> bool {
        self.sidebar_open
            && !self.editor_open
            && self.pane == Pane::Connections
            && self.connections.focus.contains_focused(window, cx)
    }

    pub(in crate::shell) fn delete_saved_connection(
        &mut self,
        id: ConnectionId,
        name: &str,
        rev: u64,
        cx: &mut Context<Self>,
    ) {
        if let Some(ctrl) = self.connections.controller.as_mut() {
            let _ = ctrl.remove_connection(id, rev);
        }
        let msg = crate::i18n::t("Conexão {} apagada").replace("{}", name);
        self.show_connections_undo_toast(msg, cx);
    }

    pub(in crate::shell) fn delete_saved_group(
        &mut self,
        id: GroupId,
        name: &str,
        rev: u64,
        member_count: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(ctrl) = self.connections.controller.as_mut() {
            let _ = ctrl.remove_group(id, rev);
        }
        let msg = crate::i18n::t("Grupo {} apagado · {} conexões em Sem grupo")
            .replacen("{}", name, 1)
            .replacen("{}", &member_count.to_string(), 1);
        self.show_connections_undo_toast(msg, cx);
    }

    /// Conecta diretamente a uma conexão salva (sem abrir o diálogo, exceto se a senha estiver
    /// ausente, o destino tiver mudado, ou a autenticação for recusada).
    #[expect(
        clippy::too_many_lines,
        reason = "Direct connect flow resolving bound secret, introspecting, and handling auth/D5 fallbacks."
    )]
    pub(in crate::shell) fn connect_to_saved_connection(
        &mut self,
        id: ConnectionId,
        compare: bool,
        confirmed_weak_tls: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if compare && !self.can_reimport_or_compare_drift() {
            if self.is_collab_guest() {
                window.push_notification(
                    crate::i18n::t("Na sala ao vivo, só o Host compara com o banco"),
                    cx,
                );
            }
            return;
        }
        let Some(ctrl) = self.connections.controller.as_mut() else {
            return;
        };
        let Some(conn) = ctrl.state().connection(&id).cloned() else {
            return;
        };
        // Ticket 14: aviso + confirmação inline na primeira conexão para TLS fraco remoto.
        if !confirmed_weak_tls && ctrl.state().needs_weak_tls_confirmation(&id) {
            self.connections.weak_tls_pending = Some((id, compare));
            cx.notify();
            return;
        }
        if confirmed_weak_tls {
            ctrl.state_mut().acknowledge_weak_tls(conn.id.clone(), conn.rev);
            self.connections.weak_tls_pending = None;
        }

        let store = ctrl.secret_store();
        let conn_for_bg = conn.clone();
        let shell_entity = cx.entity();
        window
            .spawn(cx, async move |cx| {
                let exec = cx.background_executor().clone();
                let resolved = exec
                    .spawn({
                        let conn_bg = conn_for_bg.clone();
                        async move { resolve_saved_password(&conn_bg, store.as_ref()) }
                    })
                    .await;
                let password = match resolved {
                    ResolvedSecret::NoneNeeded => db_introspect::Secret::empty(),
                    ResolvedSecret::Found(secret) => secret,
                    ResolvedSecret::MissingInVault => {
                        let _ = cx.update(|window, cx| {
                            shell_entity.update(cx, |s, cx| {
                                // D5: gravar password_saved = false e abrir diálogo com foco na senha
                                if let Some(ctrl) = s.connections.controller.as_mut() {
                                    let mut updated = conn_for_bg.clone();
                                    updated.password_saved = false;
                                    let _ = ctrl.update_connection(&conn_for_bg, updated, None);
                                }
                                s.open_connect_dialog_for_saved(
                                    &conn_for_bg,
                                    compare,
                                    connect_dialog::SavedOpenNotice::PasswordMissing,
                                    window,
                                    cx,
                                );
                            });
                        });
                        return;
                    }
                    ResolvedSecret::TargetChanged => {
                        let _ = cx.update(|window, cx| {
                            shell_entity.update(cx, |s, cx| {
                                s.open_connect_dialog_for_saved(
                                    &conn_for_bg,
                                    compare,
                                    connect_dialog::SavedOpenNotice::TargetChanged,
                                    window,
                                    cx,
                                );
                            });
                        });
                        return;
                    }
                    ResolvedSecret::VaultError(err) => {
                        let _ = cx.update(|window, cx| {
                            window.push_notification(err, cx);
                        });
                        return;
                    }
                };

                let params = conn_for_bg.to_params(password);
                let schemas = conn_for_bg.schemas.clone();
                let result = exec
                    .spawn({
                        let (params, schemas) = (params.clone(), schemas.clone());
                        async move { introspect_blocking(&params, schemas, compare) }
                    })
                    .await;

                let _ = cx.update(|window, cx| match result {
                    Ok(generated) => {
                        shell_entity.update(cx, |s, cx| {
                            if let Some(ctrl) = s.connections.controller.as_mut() {
                                ctrl.state_mut().set_document_origin(Some(DocumentOrigin {
                                    connection_id: conn_for_bg.id.clone(),
                                    rev: conn_for_bg.rev,
                                }));
                            }
                            if compare {
                                let db_src = crate::canvas::DatabaseSource {
                                    label: conn_for_bg.name.clone(),
                                    dialect: conn_for_bg.dialect.into(),
                                    schemas: conn_for_bg.schemas.clone(),
                                };
                                s.start_database_diff(&generated.dbml, db_src, cx);
                            } else {
                                let dbml = generated.dbml.clone();
                                s.edit_text(true, window, cx, move |_| Some(dbml));
                                if let Some(doc) = s.doc() {
                                    doc.diagram.update(cx, |d, cx| {
                                        d.fit();
                                        cx.notify();
                                    });
                                }
                            }
                            cx.notify();
                        });
                        if !generated.warnings.is_empty() {
                            window.push_notification(generated.warnings.join("\n"), cx);
                        }
                    }
                    Err(err) => {
                        if ConnectModel::is_auth_rejection(&err) {
                            shell_entity.update(cx, |s, cx| {
                                s.open_connect_dialog_for_saved(
                                    &conn_for_bg,
                                    compare,
                                    connect_dialog::SavedOpenNotice::PasswordRejected,
                                    window,
                                    cx,
                                );
                            });
                        } else {
                            window.push_notification(err, cx);
                        }
                    }
                });
            })
            .detach();
    }

    pub(in crate::shell) fn save_current_connection(
        &mut self,
        _: &SaveCurrentConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(unsaved) = self.connections.last_unsaved.clone() else {
            self.open_connect_dialog(false, window, cx);
            return;
        };
        self.open_connect_dialog_for_unsaved(unsaved, window, cx);
    }

    pub(in crate::shell) fn reimport_from_saved(
        &mut self,
        _: &ReimportFromSaved,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_origin_action(false, window, cx);
    }

    pub(in crate::shell) fn compare_drift_with_saved(
        &mut self,
        _: &CompareDriftWithSaved,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_origin_action(true, window, cx);
    }

    fn run_origin_action(&mut self, compare: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_reimport_or_compare_drift() {
            if self.is_collab_guest() {
                window.push_notification(
                    crate::i18n::t("Na sala ao vivo, só o Host compara com o banco"),
                    cx,
                );
            }
            return;
        }
        let status = self
            .connections
            .controller
            .as_ref()
            .map_or(OriginStatus::None, |c| c.state().origin_status());
        match status {
            OriginStatus::Current { connection_id, .. } => {
                self.connect_to_saved_connection(connection_id, compare, false, window, cx);
            }
            OriginStatus::Stale { connection_id, .. } => {
                window.push_notification(
                    crate::i18n::t("A conexão de origem foi editada desde a última importação. Reconectando com os dados atuais."),
                    cx,
                );
                self.connect_to_saved_connection(connection_id, compare, false, window, cx);
            }
            OriginStatus::Missing { .. } => {
                window.push_notification(
                    crate::i18n::t("A conexão de origem foi removida."),
                    cx,
                );
                self.open_connect_dialog(compare, window, cx);
            }
            OriginStatus::None => {
                self.open_connect_dialog(compare, window, cx);
            }
        }
    }

    /// Paleta dedicada "Conectar a…" (busca fuzzy por nome, grupo e host; Enter conecta).
    pub(in crate::shell) fn open_connect_to_saved(
        &mut self,
        _: &ConnectToSaved,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_saved_connections();
        let state_cmd = self.connections.connect_picker.clone();
        let snapshot = self
            .connections
            .controller
            .as_ref()
            .map(|c| c.state().connections.clone())
            .unwrap_or_default();
        let shell = cx.entity();
        let g = Glass::of_scaled(self.mode, self.translucent, self.ui_scale);
        window.open_dialog(cx, move |dialog, _, _| {
            let snapshot = snapshot.clone();
            let shell = shell.clone();
            let state_cmd = state_cmd.clone();
            dialog_bare(dialog, &g, 560.)
                .margin_top(px(64.))
                .content(move |content, _, cx| {
                    let query = state_cmd.read(cx).query(cx);
                    let mut ids: Vec<ConnectionId> = Vec::new();
                    let mut items: Vec<CommandItem> = Vec::new();
                    for conn in &snapshot.connections {
                        if !matches_connect_picker(conn, &snapshot, &query) {
                            continue;
                        }
                        let detail = connect_picker_detail(conn, &snapshot);
                        let name = conn.name.clone();
                        let badge = dialect_short(conn.dialect);
                        let has_pw = conn.password_saved;
                        ids.push(conn.id.clone());
                        items.push(
                            CommandItem::new()
                                .label(format!("{name} {detail}"))
                                .child(move |_, _| {
                                    div()
                                        .flex_1()
                                        .h(px(20.))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(SP_SM)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .child(
                                                    div()
                                                        .font_family(FONT_MONO)
                                                        .text_size(px(10.))
                                                        .text_color(g.text_faint)
                                                        .child(badge),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(TEXT_SM)
                                                        .text_color(g.text)
                                                        .child(name.clone()),
                                                )
                                                .when(has_pw, |d| {
                                                    d.child(
                                                        Icon::new(IconName::KeyRound)
                                                            .size(px(11.))
                                                            .text_color(g.text_faint),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .font_family(FONT_MONO)
                                                .text_size(px(11.))
                                                .text_color(g.text_faint)
                                                .truncate()
                                                .child(detail.clone()),
                                        )
                                }),
                        );
                    }
                    let shell_confirm = shell.clone();
                    let cmd = Command::new(&state_cmd)
                        .placeholder(crate::i18n::t("Conectar a…"))
                        .bordered(false)
                        .max_h(px(360.))
                        .rounded(px(11.))
                        .group(
                            CommandGroup::new()
                                .label(crate::i18n::t("Conexões"))
                                .items(items),
                        )
                        .on_confirm(move |ix, window, cx| {
                            window.close_dialog(cx);
                            if let Some(cid) = ids.get(ix.row).cloned() {
                                shell_confirm.update(cx, |s, cx| {
                                    s.connect_to_saved_connection(cid, false, false, window, cx);
                                });
                            }
                        });
                    content.child(cmd)
                })
        });
        let state_cmd = self.connections.connect_picker.clone();
        window.defer(cx, move |window, cx| {
            state_cmd.update(cx, |s, cx| s.focus(window, cx));
        });
    }

    /// Renderiza o toast de desfazer (8 s) ou pós-conexão (10 s) no canto inferior direito.
    pub(in crate::shell) fn render_connections_toast(
        &self,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let toast = self.connections.toast.as_ref()?;
        let msg = toast.message.clone();
        let action_label = toast.action_label.clone();
        let kind = toast.kind.clone();
        Some(
            div()
                .id(k::ID_CONNECTIONS_TOAST)
                .absolute()
                .bottom(px(36.))
                .right(px(16.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(9.))
                .bg(g.modal.alpha(0.96))
                .border_1()
                .border_color(g.edge_strong)
                .shadow_md()
                .flex()
                .items_center()
                .gap(px(10.))
                .on_hover(cx.listener(|this, hovered, _, _| {
                    if let Some(t) = this.connections.toast.as_mut() {
                        t.paused = *hovered;
                    }
                }))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(g.text)
                        .child(msg),
                )
                .child(
                    div()
                        .id(k::ID_CONNECTIONS_TOAST_ACTION)
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(5.))
                        .bg(g.accent)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(gpui_kit::white())
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| match &kind {
                            PanelToastKind::Undo => this.trigger_connections_undo(cx),
                            PanelToastKind::PostConnect(unsaved) => {
                                this.connections.toast = None;
                                this.open_connect_dialog_for_unsaved(unsaved.clone(), window, cx);
                            }
                        }))
                        .child(action_label),
                )
                .child(
                    div()
                        .id(k::ID_CONNECTIONS_TOAST_DISMISS)
                        .p(px(2.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_color(g.text_faint)
                        .hover({
                            let h = g.hover;
                            move |s| s.bg(h)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.connections.toast = None;
                            cx.notify();
                        }))
                        .child(Icon::new(IconName::X).size(px(12.))),
                ),
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI sidebar pane builder; splitting obscures tree hierarchy."
    )]
    pub(in crate::shell) fn connections_pane(
        &self,
        g: &Glass,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let header = div()
            .h(PANEL_HEADER_H)
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(14.))
            .pr(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(g.text)
            .child(crate::i18n::t("Conexões"))
            .child(div().flex_1())
            .child(
                Self::pane_icon_btn(
                    g,
                    k::ID_CONNECTIONS_SEARCH_BTN,
                    IconName::Search,
                    crate::i18n::t("Buscar conexões"),
                    Box::new(FocusConnectionsSearch),
                ),
            )
            .child(
                Self::pane_icon_btn(
                    g,
                    k::ID_CONNECTIONS_NEW_GROUP_BTN,
                    IconName::Folder,
                    crate::i18n::t("Novo grupo…"),
                    Box::new(NewConnectionGroup),
                ),
            )
            .child(
                Self::pane_icon_btn(
                    g,
                    k::ID_CONNECTIONS_NEW_BTN,
                    IconName::Plus,
                    crate::i18n::t("Nova conexão"),
                    Box::new(ConnectDatabase),
                ),
            )
            .child(Self::pane_icon_btn(
                g,
                k::ID_CONNECTIONS_CLOSE_BTN,
                IconName::ChevronsLeft,
                crate::i18n::t("Fechar painel"),
                Box::new(ToggleSidebar),
            ));

        let search_bar = self.connections.search_open.then(|| {
            div()
                .px(px(10.))
                .pb(px(6.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .id(k::ID_CONNECTIONS_SEARCH)
                        .flex_1()
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(g.input_solid)
                        .border_1()
                        .border_color(g.edge_strong)
                        .flex()
                        .items_center()
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key == "escape" {
                                this.close_connections_search(window, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .children(
                            self.connections
                                .search_input
                                .as_ref()
                                .map(|(inp, _)| Input::new(inp).small().appearance(false)),
                        ),
                )
        });

        let new_group_bar = self.connections.new_group_input.as_ref().map(|(inp, _)| {
            div()
                .px(px(10.))
                .pb(px(6.))
                .child(
                    div()
                        .id(k::ID_CONNECTIONS_NEW_GROUP_INPUT)
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .bg(g.input_solid)
                        .border_1()
                        .border_color(g.accent)
                        .flex()
                        .items_center()
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                            if ev.keystroke.key == "escape" {
                                this.connections.new_group_input = None;
                                window.focus(&this.connections.focus, cx);
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }))
                        .child(Input::new(inp).small().appearance(false)),
                )
        });

        let body = if let Some(ctrl) = &self.connections.controller {
            let st = ctrl.state();
            if let Some(err) = &st.last_error {
                let path = ctrl.path().to_path_buf();
                div()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(g.danger)
                            .child(Icon::new(IconName::TriangleAlert).size(px(14.)))
                            .child(crate::i18n::t("Não foi possível ler connections.json")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(g.text_faint)
                            .child(err.clone()),
                    )
                    .child(
                        div()
                            .id(k::ID_CONNECTIONS_REVEAL_FILE)
                            .self_start()
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .bg(g.input)
                            .border_1()
                            .border_color(g.edge_strong)
                            .text_size(px(11.5))
                            .text_color(g.text)
                            .cursor_pointer()
                            .on_click(move |_, _, _| reveal_file_in_os(&path))
                            .child(crate::i18n::t("Mostrar arquivo")),
                    )
            } else if st.connections.connections.is_empty() && st.connections.groups.is_empty() {
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(g.text_muted)
                            .child(crate::i18n::t("Nenhuma conexão salva ainda.")),
                    )
                    .child(
                        div()
                            .id(k::ID_CONNECTIONS_EMPTY_NEW)
                            .self_start()
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(7.))
                            .bg(g.accent)
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(gpui_kit::white())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_connect_dialog(false, window, cx);
                            }))
                            .child(crate::i18n::t("Nova conexão")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(g.text_faint)
                            .child(crate::i18n::t(
                                "Use Conectar a… na paleta de comandos para acesso rápido.",
                            )),
                    )
            } else {
                let listing = build_panel_listing(&st.connections, &st.search_query);
                let mut list = div().flex().flex_col().py(px(4.));
                match listing {
                    PanelListing::Flat(conns) => {
                        for (idx, conn) in conns.iter().enumerate() {
                            list = list.child(self.connection_row(g, idx, conn, window, cx));
                        }
                    }
                    PanelListing::Grouped(sections) => {
                        for (sidx, section) in sections.iter().enumerate() {
                            let (group_id_opt, title, rev, collapsed) = match &section.group {
                                Some(grp) => (
                                    Some(grp.id.clone()),
                                    grp.name.clone(),
                                    grp.rev,
                                    section.collapsed,
                                ),
                                None => (
                                    None,
                                    crate::i18n::t("Sem grupo").to_owned(),
                                    0,
                                    false,
                                ),
                            };
                            let count = section.connections.len();
                            let drop_group_id = group_id_opt.clone();
                            let is_renaming_grp = group_id_opt.as_ref().is_some_and(|gid| {
                                self.connections
                                    .renaming_group
                                    .as_ref()
                                    .is_some_and(|(rg, _)| rg == gid)
                            });

                            let header_row = div()
                                .id(("conn-grp", sidx))
                                .h(px(k::SAVED_CONN_ROW_H_PX))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .cursor_pointer()
                                .hover({
                                    let h = g.hover;
                                    move |s| s.bg(h)
                                })
                                .on_drop(cx.listener(
                                    move |this, drag: &ConnectionDrag, _, cx| {
                                        if let Some(ctrl) = this.connections.controller.as_mut() {
                                            let _ = ctrl.move_to_group(
                                                drag.id.clone(),
                                                drop_group_id.clone(),
                                                drag.rev,
                                            );
                                        }
                                        cx.notify();
                                    },
                                ))
                                .when_some(group_id_opt.clone(), |d, gid| {
                                    d.on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(ctrl) = this.connections.controller.as_mut() {
                                            let _ = ctrl.set_collapsed(gid.clone(), !collapsed, rev);
                                        }
                                        cx.notify();
                                    }))
                                })
                                .child(
                                    Icon::new(if collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(px(12.))
                                    .text_color(g.text_faint),
                                )
                                .child(if is_renaming_grp {
                                    div()
                                        .flex_1()
                                        .on_key_down(cx.listener(
                                            |this, ev: &KeyDownEvent, window, cx| {
                                                if ev.keystroke.key == "escape" {
                                                    this.cancel_inline_rename(window, cx);
                                                    cx.stop_propagation();
                                                }
                                            },
                                        ))
                                        .children(self.connections.rename_input.as_ref().map(
                                            |(inp, _)| Input::new(inp).small().appearance(false),
                                        ))
                                } else {
                                    div()
                                        .flex_1()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(g.text_muted)
                                        .truncate()
                                        .child(title.clone())
                                })
                                .child(
                                    div()
                                        .font_family(FONT_MONO)
                                        .text_size(px(10.5))
                                        .text_color(g.text_faint)
                                        .child(count.to_string()),
                                )
                                .when_some(group_id_opt, |d, gid| {
                                    let shell_e = cx.entity();
                                    let grp_name = title.clone();
                                    d.child(
                                        motion::dropdown(
                                            ("conn-grp-menu", sidx),
                                            Button::new(("conn-grp-menu-btn", sidx))
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Ellipsis),
                                            Anchor::TopRight,
                                            self.connections.focus.clone(),
                                            move |menu, _, _| {
                                                let s1 = shell_e.clone();
                                                let s2 = shell_e.clone();
                                                let gid1 = gid.clone();
                                                let gid2 = gid.clone();
                                                let n1 = grp_name.clone();
                                                let n2 = grp_name.clone();
                                                menu.item(
                                                    PopupMenuItem::new(crate::i18n::t(
                                                        "Renomear grupo",
                                                    ))
                                                    .on_click(move |_, window, cx| {
                                                        s1.update(cx, |s, cx| {
                                                            s.begin_rename_group(
                                                                gid1.clone(),
                                                                rev,
                                                                n1.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(crate::i18n::t(
                                                        "Apagar grupo",
                                                    ))
                                                    .on_click(move |_, _, cx| {
                                                        s2.update(cx, |s, cx| {
                                                            s.delete_saved_group(
                                                                gid2.clone(),
                                                                &n2,
                                                                rev,
                                                                count,
                                                                cx,
                                                            );
                                                        });
                                                    }),
                                                )
                                            },
                                        ),
                                    )
                                });

                            list = list.child(header_row);
                            if !collapsed {
                                for (cidx, conn) in section.connections.iter().enumerate() {
                                    let row_idx = sidx * 1000 + cidx;
                                    list = list
                                        .child(self.connection_row(g, row_idx, conn, window, cx));
                                }
                            }
                        }
                    }
                }
                list
            }
        } else {
            div()
        };

        div()
            .id(k::ID_CONNECTIONS_PANE)
            .key_context(actions::CONNECTIONS_PANEL)
            .track_focus(&self.connections.focus)
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                if key == "f2" || (cfg!(target_os = "macos") && key == "enter") {
                    if let Some(ctrl) = &this.connections.controller
                        && let Some(sel) = ctrl.state().selected_id.clone()
                        && let Some(conn) = ctrl.state().connection(&sel).cloned()
                    {
                        this.begin_rename_connection(conn.id, conn.name, window, cx);
                        cx.stop_propagation();
                    }
                } else if key == "enter" {
                    if let Some(ctrl) = &this.connections.controller
                        && let Some(sel) = ctrl.state().selected_id.clone()
                    {
                        this.connect_to_saved_connection(sel, false, false, window, cx);
                        cx.stop_propagation();
                    }
                } else if key == "escape" {
                    if this.connections.rename_input.is_some() {
                        this.cancel_inline_rename(window, cx);
                        cx.stop_propagation();
                    } else if this.connections.weak_tls_pending.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                    }
                }
            }))
            .child(header)
            .children(search_bar)
            .children(new_group_bar)
            .child(
                div()
                    .id(k::ID_CONNECTIONS_BODY)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_color(g.edge_soft)
                    .child(body),
            )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Declarative GPUI row with actions, drag-and-drop and weak-TLS confirmation."
    )]
    fn connection_row(
        &self,
        g: &Glass,
        idx: usize,
        conn: &SavedConnection,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(ctrl) = &self.connections.controller else {
            return div();
        };
        let st = ctrl.state();
        let selected = st.selected_id.as_ref() == Some(&conn.id);
        let in_use = st.is_connection_in_use(&conn.id);
        let is_renaming = st
            .renaming
            .as_ref()
            .is_some_and(|(rid, _)| *rid == conn.id);
        let weak_tls = needs_weak_tls_warning(conn);
        let weak_pending = self
            .connections
            .weak_tls_pending
            .as_ref()
            .filter(|(pid, _)| *pid == conn.id)
            .map(|(_, cmp)| *cmp);
        let secondary = format_secondary_line(conn);
        let badge = dialect_short(conn.dialect);

        let cid_click = conn.id.clone();
        let cid_connect = conn.id.clone();
        let conn_for_menu = conn.clone();
        let groups_for_menu = st.connections.groups.clone();
        let shell_e = cx.entity();
        let drag_payload = ConnectionDrag {
            id: conn.id.clone(),
            name: conn.name.clone(),
            rev: conn.rev,
        };
        let tooltip_text = secondary.clone();
        let aria = format!("{} ({})", conn.name, secondary);

        let row = div()
            .id(("conn-row", idx))
            .role(Role::Button)
            .aria_label(aria)
            .h(px(k::SAVED_CONN_ROW_H_PX))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .when(selected, |d| d.bg(g.active))
            .hover({
                let h = g.hover;
                move |s| s.bg(h)
            })
            .on_drag(drag_payload, |drag, _, _, cx| {
                let name = drag.name.clone();
                cx.new(|_| ConnectionDragPreview { name })
            })
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                if let Some(ctrl) = this.connections.controller.as_mut() {
                    ctrl.state_mut().select(Some(cid_click.clone()));
                }
                window.focus(&this.connections.focus, cx);
                if ev.click_count() >= 2 {
                    this.connect_to_saved_connection(cid_click.clone(), false, false, window, cx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .w(px(20.))
                    .flex_none()
                    .font_family(FONT_MONO)
                    .text_size(px(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text_faint)
                    .child(badge),
            )
            .child(if is_renaming {
                div()
                    .flex_1()
                    .min_w_0()
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "escape" {
                            this.cancel_inline_rename(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .children(
                        self.connections
                            .rename_input
                            .as_ref()
                            .map(|(inp, _)| Input::new(inp).small().appearance(false)),
                    )
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(g.text)
                            .truncate()
                            .child(conn.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(g.text_faint)
                            .truncate()
                            .child(secondary),
                    )
            })
            .when(conn.password_saved, |d| {
                d.child(
                    Icon::new(IconName::KeyRound)
                        .size(px(11.))
                        .text_color(g.text_faint),
                )
            })
            .when(weak_tls, |d| {
                d.child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(12.))
                        .text_color(g.warning),
                )
            })
            .when(in_use, |d| {
                d.child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(g.accent.opacity(0.16))
                        .text_size(px(9.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(g.accent)
                        .child(crate::i18n::t("em uso")),
                )
            })
            .child(
                Button::new(("conn-play", idx))
                    .ghost()
                    .xsmall()
                    .icon(IconName::PlugZap)
                    .tooltip(crate::i18n::t("Conectar"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.connect_to_saved_connection(
                            cid_connect.clone(),
                            false,
                            false,
                            window,
                            cx,
                        );
                    })),
            )
            .child(motion::dropdown(
                ("conn-menu", idx),
                Button::new(("conn-menu-btn", idx))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Ellipsis),
                Anchor::TopRight,
                self.connections.focus.clone(),
                move |menu, _, _| {
                    let c = conn_for_menu.clone();
                    let groups = groups_for_menu.clone();
                    let mut m = menu
                        .item(PopupMenuItem::new(crate::i18n::t("Conectar")).on_click({
                            let s = shell_e.clone();
                            let id = c.id.clone();
                            move |_, window, cx| {
                                s.update(cx, |s, cx| {
                                    s.connect_to_saved_connection(id.clone(), false, false, window, cx);
                                });
                            }
                        }))
                        .item(PopupMenuItem::new(crate::i18n::t("Comparar")).on_click({
                            let s = shell_e.clone();
                            let id = c.id.clone();
                            move |_, window, cx| {
                                s.update(cx, |s, cx| {
                                    s.connect_to_saved_connection(id.clone(), true, false, window, cx);
                                });
                            }
                        }))
                        .item(PopupMenuItem::new(crate::i18n::t("Editar")).on_click({
                            let s = shell_e.clone();
                            let c2 = c.clone();
                            move |_, window, cx| {
                                s.update(cx, |s, cx| {
                                    s.open_connect_dialog_for_saved(
                                        &c2,
                                        false,
                                        connect_dialog::SavedOpenNotice::None,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }))
                        .item(PopupMenuItem::new(crate::i18n::t("Renomear")).on_click({
                            let s = shell_e.clone();
                            let id = c.id.clone();
                            let name = c.name.clone();
                            move |_, window, cx| {
                                s.update(cx, |s, cx| {
                                    s.begin_rename_connection(id.clone(), name.clone(), window, cx);
                                });
                            }
                        }))
                        .item(PopupMenuItem::new(crate::i18n::t("Duplicar")).on_click({
                            let s = shell_e.clone();
                            let id = c.id.clone();
                            move |_, _, cx| {
                                s.update(cx, |s, cx| {
                                    if let Some(ctrl) = s.connections.controller.as_mut() {
                                        let _ = ctrl.duplicate_connection(
                                            id.clone(),
                                            new_connection_id(),
                                            None,
                                        );
                                    }
                                    cx.notify();
                                });
                            }
                        }))
                        .item(
                            PopupMenuItem::new(crate::i18n::t("Copiar string mascarada")).on_click({
                                let masked = masked_connection_url(&c);
                                move |_, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(masked.clone()));
                                    window.push_notification(
                                        crate::i18n::t("String mascarada copiada"),
                                        cx,
                                    );
                                }
                            }),
                        );
                    // Mover para grupo…
                    if !groups.is_empty() {
                        m = m.separator();
                        m = m.item(
                            PopupMenuItem::new(format!(
                                "{} → {}",
                                crate::i18n::t("Mover para grupo…"),
                                crate::i18n::t("Sem grupo")
                            ))
                            .on_click({
                                let s = shell_e.clone();
                                let id = c.id.clone();
                                let rev = c.rev;
                                move |_, _, cx| {
                                    s.update(cx, |s, cx| {
                                        if let Some(ctrl) = s.connections.controller.as_mut() {
                                            let _ = ctrl.move_to_group(id.clone(), None, rev);
                                        }
                                        cx.notify();
                                    });
                                }
                            }),
                        );
                        for grp in groups {
                            let s = shell_e.clone();
                            let id = c.id.clone();
                            let gid = grp.id.clone();
                            let rev = c.rev;
                            m = m.item(
                                PopupMenuItem::new(format!("→ {}", grp.name)).on_click(
                                    move |_, _, cx| {
                                        s.update(cx, |s, cx| {
                                            if let Some(ctrl) = s.connections.controller.as_mut() {
                                                let _ = ctrl.move_to_group(
                                                    id.clone(),
                                                    Some(gid.clone()),
                                                    rev,
                                                );
                                            }
                                            cx.notify();
                                        });
                                    },
                                ),
                            );
                        }
                    }
                    m.separator()
                        .item(PopupMenuItem::new(crate::i18n::t("Apagar")).on_click({
                            let s = shell_e.clone();
                            let id = c.id.clone();
                            let name = c.name.clone();
                            let rev = c.rev;
                            move |_, _, cx| {
                                s.update(cx, |s, cx| {
                                    s.delete_saved_connection(id.clone(), &name, rev, cx);
                                });
                            }
                        }))
                },
            ));

        let weak_banner = weak_pending.map(|compare| {
            let cid = conn.id.clone();
            div()
                .mx(px(10.))
                .my(px(4.))
                .p(px(8.))
                .rounded(px(6.))
                .bg(g.warning.opacity(0.12))
                .border_1()
                .border_color(g.warning.opacity(0.4))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(g.text)
                        .child(crate::i18n::t(k::SAVED_CONNECTIONS_WEAK_TLS_WARN_PT)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .id(("weak-tls-ok", idx))
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .bg(g.warning)
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(gpui_kit::black())
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.connect_to_saved_connection(
                                        cid.clone(),
                                        compare,
                                        true,
                                        window,
                                        cx,
                                    );
                                }))
                                .child(crate::i18n::t(k::SAVED_CONNECTIONS_WEAK_TLS_CONFIRM_PT)),
                        )
                        .child(
                            div()
                                .id(("weak-tls-cancel", idx))
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .bg(g.input)
                                .text_size(px(11.))
                                .text_color(g.text_muted)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.connections.weak_tls_pending = None;
                                    cx.notify();
                                }))
                                .child(crate::i18n::t("Cancelar")),
                        ),
                )
        });

        div().flex().flex_col().child(row).children(weak_banner)
    }

    /// Registra uma conexão não salva recém-concluída e dispara o toast de 10 s (D9).
    pub(in crate::shell) fn record_unsaved_connection_success(
        &mut self,
        params: &db_introspect::ConnectionParams,
        schemas: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let mut clean = params.clone();
        clean.password = db_introspect::Secret::empty();
        let suggested = suggest_name(&clean);
        self.show_post_connect_toast(
            LastUnsavedConnection {
                suggested_name: suggested,
                params: clean,
                schemas,
            },
            cx,
        );
    }
}
