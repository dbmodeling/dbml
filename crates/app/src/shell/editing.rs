//! Edição: patches textuais do DBML, undo/redo, edição inline e ações sobre tabelas/colunas.

use super::edit_lock::{
    EditLock, ROOM_TEXT_UNDO_NOTICE, RoomHistoryStep, gate_patch, is_room_text_only,
    room_history_step,
};
use super::editing_ops::patched;
use super::*;

impl Shell {
    // ---- trava de edição (gate único) ----

    /// Estado da trava de edição na aba ativa: modo Comparar ou papel Viewer na sala ao vivo.
    pub(super) fn edit_lock(&self, cx: &App) -> EditLock {
        EditLock::from_state(self.diff_active(cx), self.collab_viewer_lock())
    }

    /// Consulta a trava antes de uma mutação da UI; avisa o Viewer com um toast curto.
    pub(super) fn announce_lock(&self, window: &mut Window, cx: &mut App) -> EditLock {
        let lock = self.edit_lock(cx);
        if let Some(msg) = lock.notice() {
            window.push_notification(crate::i18n::t(msg), cx);
        }
        lock
    }

    /// `true` quando a mutação deve ser recusada (já avisando o Viewer).
    pub(super) fn refuse_mutation(&self, window: &mut Window, cx: &mut App) -> bool {
        self.announce_lock(window, cx).is_locked()
    }

    // ---- ações: editor ----

    pub(super) fn format_document(
        &mut self,
        _: &FormatDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let formatted = dbml_edit::format(&text);
        if formatted != text {
            // replace_all entra no histórico: Ctrl+Z desfaz a formatação
            doc.editor
                .update(cx, |e, cx| e.replace_all(formatted, window, cx));
        }
    }

    /// Aplica um preset de colunas à tabela selecionada (um passo de undo via `edit_text`).
    pub(crate) fn apply_column_preset(
        &mut self,
        preset: dbml_edit::ColumnPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let Some(table) = doc.diagram.read(cx).selection_state().0 else {
            window.push_notification(
                crate::i18n::t("Selecione uma tabela para adicionar a predefinição de coluna"),
                cx,
            );
            return;
        };
        let text = doc.editor.read(cx).value().to_string();
        match dbml_edit::add_column_preset_text(&text, &table, preset) {
            None => window.push_notification(
                crate::i18n::t("Tabela '{}' não encontrada").replace("{}", &table),
                cx,
            ),
            Some(new) if new == text => {
                window.push_notification(
                    crate::i18n::t("{}: as colunas já existem").replace("{}", preset.label()),
                    cx,
                );
            }
            Some(new) => self.edit_text(false, window, cx, move |_| Some(new)),
        }
    }

    pub(super) fn add_preset_uuid_pk(
        &mut self,
        _: &AddPresetUuidPk,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_column_preset(dbml_edit::ColumnPreset::UuidPk, w, cx);
    }

    pub(super) fn add_preset_bigint_pk(
        &mut self,
        _: &AddPresetBigIntPk,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_column_preset(dbml_edit::ColumnPreset::BigIntPk, w, cx);
    }

    pub(super) fn add_preset_timestamps(
        &mut self,
        _: &AddPresetTimestamps,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_column_preset(dbml_edit::ColumnPreset::Timestamps, w, cx);
    }

    pub(super) fn add_preset_soft_delete(
        &mut self,
        _: &AddPresetSoftDelete,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_column_preset(dbml_edit::ColumnPreset::SoftDelete, w, cx);
    }

    pub(super) fn move_line(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let Some(doc) = self.doc() else { return };
        doc.editor.update(cx, |e, cx| {
            let text = e.value().to_string();
            let pos = e.cursor_position();
            let Some((range, new)) = dbml_edit::swap_lines(&text, pos.line as usize, up) else {
                return;
            };
            e.set_selected_range(range, cx);
            e.replace(new, window, cx);
            let line = if up { pos.line - 1 } else { pos.line + 1 };
            e.set_cursor_position(
                lsp_types::Position {
                    line,
                    character: pos.character,
                },
                window,
                cx,
            );
        });
    }

    pub(super) fn move_line_up(
        &mut self,
        _: &MoveLineUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_line(true, window, cx);
    }

    pub(super) fn move_line_down(
        &mut self,
        _: &MoveLineDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_line(false, window, cx);
    }

    /// Abre o editor e põe o cursor no início do diagnóstico.
    pub(super) fn reveal(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor_open = true;
        self.sidebar_open = false;
        self.save_prefs();
        if let Some(doc) = self.doc() {
            doc.editor.update(cx, |e, cx| {
                let text = e.value().to_string();
                let before = &text[..offset.min(text.len())];
                let line = before.matches('\n').count() as u32;
                let character = before.rsplit('\n').next().unwrap_or("").chars().count() as u32;
                e.set_cursor_position(lsp_types::Position { line, character }, window, cx);
            });
        }
        cx.notify();
    }

    /// Aplica uma transformação no texto do arquivo ativo (com undo) e atualiza o canvas.
    pub(super) fn edit_text(
        &mut self,
        relayout: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&str) -> Option<String>,
    ) {
        // gate único: modo Comparar e Viewer são somente leitura (nenhuma ação da UI edita o DBML)
        let lock = self.announce_lock(window, cx);
        self.edit_text_with(lock, relayout, window, cx, f);
    }

    /// [`Self::edit_text`] com a trava já consultada: "Trazer para o modelo" é a única edição
    /// que parte do próprio modo Comparar.
    pub(super) fn edit_text_with(
        &mut self,
        lock: EditLock,
        relayout: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&str) -> Option<String>,
    ) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let text = doc.editor.read(cx).value().to_string();
        let Some(new) = gate_patch(lock, &text, f) else {
            return;
        };
        let before = Self::snapshot_of(doc, cx);
        doc.history.push(before);
        let schema = dbml_analysis::analyze(&new);
        let new_arc: std::sync::Arc<str> = std::sync::Arc::from(new.as_str());
        doc.last_text = new_arc;
        doc.dirty = doc.last_text.as_ref() != doc.saved_text.as_ref();
        self.suppress_history = true;
        doc.editor
            .update(cx, |e, cx| e.replace_all(new, window, cx));
        self.suppress_history = false;
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.diagram.update(cx, |d, cx| {
                d.set_schema(schema);
                if relayout {
                    d.relayout();
                }
                cx.notify();
            });
        }
        self.schedule_autosave(self.active, window, cx);
        cx.notify();
    }

    pub(super) fn apply_snapshot(
        &mut self,
        snap: crate::history::DocSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let cur_text = doc.editor.read(cx).value().to_string();
        let new_text = snap.text.to_string();
        let schema = dbml_analysis::analyze(&new_text);
        // cancela qualquer análise pendente de antes do undo para que `set_schema` atrasado não
        // reexpanda grupos recolhidos
        doc.parse_gen += 1;
        doc.parse_task = None;
        doc.last_text = snap.text;
        doc.dirty = doc.last_text.as_ref() != doc.saved_text.as_ref();
        let editor = doc.editor.clone();
        let diagram = doc.diagram.clone();
        if cur_text != new_text {
            self.suppress_history = true;
            editor.update(cx, |e, cx| e.replace_all(new_text, window, cx));
            self.suppress_history = false;
        }
        let edges_changed = *diagram.read(cx).edges() != snap.edges;
        let detail_changed = *diagram.read(cx).detail() != snap.detail;
        let collapsed_changed = *diagram.read(cx).collapsed_group_names() != snap.collapsed;
        let old_pos = diagram.read(cx).positions_snapshot();
        diagram.update(cx, |d, cx| {
            // restaura recolhidos antes de `apply_snapshot` para que `sync_selection_with_blocks`
            // enxergue o estado restaurado e não limpe a seleção de tabelas que voltaram a aparecer
            d.set_collapsed_groups(snap.collapsed);
            d.apply_snapshot(
                schema,
                std::sync::Arc::unwrap_or_clone(snap.pos),
                snap.selected,
                snap.selected_enum,
                snap.multi,
            );
            d.set_edges(snap.edges);
            d.set_detail(snap.detail);
            cx.notify();
        });
        if edges_changed && let Some(doc) = self.docs.get(self.active) {
            Self::save_edges(doc, self.collab_blocks_disk(doc.id), cx);
        }
        if detail_changed {
            self.save_active_detail(cx);
            if let Some(doc) = self.docs.get(self.active) {
                let doc_id = doc.id;
                let detail = diagram.read(cx).detail().clone();
                self.publish_collab_detail(doc_id, &detail);
            }
        }
        if collapsed_changed && let Some(doc) = self.docs.get(self.active) {
            let doc_id = doc.id;
            Self::save_collapsed_groups(doc, self.collab_blocks_disk(doc_id), cx);
            let collapsed = diagram.read(cx).collapsed_group_names().clone();
            self.publish_collab_collapsed(doc_id, &collapsed);
        }
        // em sala, posições restauradas pelo undo/redo também vão para os peers
        if let Some(doc) = self.docs.get(self.active)
            && self.collab_owns(doc.id)
            && self.collab_bridge.can_publish()
        {
            for (name, (x, y)) in diagram.read(cx).positions_snapshot() {
                if old_pos.get(&name) != Some(&(x, y)) {
                    self.collab_bridge
                        .push_local_table_pos(name, f64::from(x), f64::from(y));
                }
            }
        }
        self.schedule_autosave(self.active, window, cx);
        self.publish_recovery(cx);
        cx.notify();
    }

    /// Comparando com um banco, "Trazer para o modelo" edita o texto: desfazer tem de valer ali.
    fn refuse_history_step(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.comparing_database(cx) && !self.collab_viewer_lock() {
            return false;
        }
        self.refuse_mutation(window, cx)
    }

    pub(super) fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        // D6: Ctrl+Z vai para a pilha do painel Conexões quando o foco está nele.
        let panel_can_undo = self
            .connections
            .controller
            .as_ref()
            .is_some_and(|c| c.state().can_undo());
        if crate::saved_connections::should_route_undo_to_panel(
            self.connections_panel_focused(window, cx),
            panel_can_undo,
        ) {
            self.trigger_connections_undo(cx);
            return;
        }
        // undo/redo também mutam o documento: Viewer e modo Comparar recusam
        if self.refuse_history_step(window, cx) {
            return;
        }
        self.history_step(true, window, cx);
    }

    pub(super) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        // undo/redo também mutam o documento: Viewer e modo Comparar recusam
        if self.refuse_history_step(window, cx) {
            return;
        }
        self.history_step(false, window, cx);
    }

    /// Desfaz (`undo`) ou refaz. Em sala, entradas que só mudariam o texto são descartadas (com
    /// aviso) e o passo segue para a próxima entrada aplicável, sem travar a pilha.
    fn history_step(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let in_room = self
            .docs
            .get(self.active)
            .is_some_and(|d| self.collab_owns(d.id));
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let cur = Self::snapshot_of(doc, cx);
        if !in_room {
            let step = if undo {
                doc.history.undo(cur)
            } else {
                doc.history.redo(cur)
            };
            if let Some(snap) = step {
                self.apply_snapshot(snap, window, cx);
            }
            return;
        }
        let text_only = |t: &crate::history::DocSnapshot| is_room_text_only(&cur, t);
        let (step, discarded) = if undo {
            doc.history.undo_skipping(cur.clone(), text_only)
        } else {
            doc.history.redo_skipping(cur.clone(), text_only)
        };
        if discarded > 0 {
            window.push_notification(crate::i18n::t(ROOM_TEXT_UNDO_NOTICE), cx);
        }
        if let Some(target) = step
            && let RoomHistoryStep::Apply(snap) = room_history_step(&cur, target)
        {
            self.apply_snapshot(snap, window, cx);
        }
    }

    pub(super) fn start_edit(
        &mut self,
        target: EditTarget,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // edição inline (renomear, nota, coluna) não abre para quem não pode mutar
        if self.refuse_mutation(window, cx) {
            return;
        }
        let state = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let handle = state.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        let sub = cx.subscribe_in(
            &state,
            window,
            |this: &mut Shell, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    cx.notify();
                }
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_edit(window, cx);
                }
                InputEvent::Focus => {}
            },
        );
        self.editing = Some((target, state, sub));
        cx.notify();
    }

    /// Esc no campo de edição inline: descarta o valor (sem patch) e devolve o foco ao canvas.
    /// Fora de uma edição inline, o Esc segue adiante.
    pub(super) fn cancel_edit(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        let editing_focused = self
            .editing
            .as_ref()
            .is_some_and(|(_, state, _)| state.read(cx).focus_handle(cx).is_focused(window));
        if !editing_focused {
            cx.propagate();
            return;
        }
        // a assinatura sai junto com o estado: o blur que vem depois não aplica o valor
        self.editing = None;
        if let Some(doc) = self.doc() {
            let canvas = doc.diagram.read(cx).focus_handle(cx);
            window.focus(&canvas, cx);
        }
        cx.notify();
    }

    /// Aplica um tipo selecionado via autocomplete imediatamente.
    pub(super) fn apply_column_type(
        &mut self,
        table: &str,
        col: &str,
        ty: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing = None;
        if !ty.is_empty() {
            self.edit_text(false, window, cx, |t| {
                dbml_edit::set_column_type(t, table, col, ty)
            });
        }
        cx.notify();
    }

    /// Aplica o campo em edição no DBML. Nomes inválidos são recusados com aviso.
    pub(super) fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, state, _)) = self.editing.take() else {
            return;
        };
        let value = state.read(cx).value().trim().to_string();
        let ident = !value.is_empty() && value.chars().all(|c| c.is_alphanumeric() || c == '_');
        match target {
            EditTarget::Table(old) if value != old => {
                if ident {
                    self.rename_table(&old, &value, window, cx);
                } else {
                    window.push_notification(
                        crate::i18n::t("Nome de tabela inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            EditTarget::TableNote(table) => {
                let opt = (!value.is_empty()).then_some(value.as_str());
                self.edit_text(false, window, cx, |t| {
                    patched(t, dbml_edit::set_table_note(t, &table, opt))
                });
            }
            EditTarget::ColName(table, old) if value != old => {
                if ident {
                    self.edit_text(false, window, cx, |t| {
                        dbml_edit::rename_column(t, &table, &old, &value)
                    });
                } else {
                    window.push_notification(
                        crate::i18n::t("Nome de coluna inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            EditTarget::ColType(table, col) if !value.is_empty() => {
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::set_column_type(t, &table, &col, &value)
                });
            }
            EditTarget::ColDefault(table, col) => {
                let opt = (!value.is_empty()).then_some(value.as_str());
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::set_column_default(t, &table, &col, opt)
                });
            }
            EditTarget::ColCheck(table, col) => {
                let opt = (!value.is_empty()).then_some(value.as_str());
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::set_column_check(t, &table, &col, opt)
                });
            }
            EditTarget::ColNote(table, col) => {
                let opt = (!value.is_empty()).then_some(value.as_str());
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::set_column_note(t, &table, &col, opt)
                });
            }
            EditTarget::IndexName(table, idx) => {
                let existing = self.doc().and_then(|d| {
                    d.diagram
                        .read(cx)
                        .schema()
                        .table(&table)
                        .and_then(|tb| tb.indexes.get(idx).cloned())
                });
                if let Some(mut ix) = existing {
                    ix.name = (!value.is_empty()).then(|| value.clone());
                    self.edit_text(false, window, cx, |t| {
                        dbml_edit::update_index(t, &table, idx, &ix)
                    });
                }
            }
            EditTarget::PropKey(owner, old) if value != old => {
                let mut renamed = false;
                self.edit_text(false, window, cx, |t| {
                    let new = dbml_edit::rename_custom_property(t, owner.target(), &old, &value);
                    renamed = new.is_some();
                    new
                });
                if !renamed {
                    window.push_notification(
                        crate::i18n::t("Chave inválida: vazia, reservada ou já usada."),
                        cx,
                    );
                }
            }
            EditTarget::PropValue(owner, key, old) if value != old => {
                let literal = dbml_edit::property_literal(&value);
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::set_custom_property(t, owner.target(), &key, Some(&literal))
                });
            }
            EditTarget::RecordCell(table, row, col, old) if value != old => {
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::update_record_cell(t, &table, row, col, &value)
                });
            }
            EditTarget::Enum(_)
            | EditTarget::EnumVal(_, _)
            | EditTarget::NewEnumVal(_)
            | EditTarget::NewJunction(_, _) => {
                self.commit_enum_or_junction_edit(target, &value, ident, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Renomeia a tabela no DBML; posição, seleção e nível de detalhe acompanham o nome.
    pub(super) fn rename_table(
        &mut self,
        old: &str,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let (key, at) = {
            let d = doc.diagram.read(cx);
            let key = d
                .schema()
                .table(old)
                .map_or_else(|| old.to_owned(), schema::Table::qualified_name);
            let at = d.positions().get(&key).copied();
            (key, at)
        };
        self.edit_text(false, window, cx, |t| {
            Some(dbml_edit::rename_table(t, old, new))
        });
        self.with_diagram(cx, |d| d.rename(&key, new, at));
        self.save_active_detail(cx);
        if let Some(doc) = self.docs.get(self.active) {
            let doc_id = doc.id;
            let detail = doc.diagram.read(cx).detail().clone();
            self.publish_collab_detail(doc_id, &detail);
        }
    }

    fn commit_enum_or_junction_edit(
        &mut self,
        target: EditTarget,
        value: &str,
        ident: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            EditTarget::Enum(old) if value != old => {
                if ident {
                    let new = value.to_string();
                    self.edit_text(false, window, cx, |t| {
                        Some(dbml_edit::rename_enum(t, &old, &new))
                    });
                    self.with_diagram(cx, |d| d.rename_enum(&old, value));
                } else {
                    window.push_notification(
                        crate::i18n::t("Nome de enum inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            EditTarget::EnumVal(en, old) if value != old => {
                if ident {
                    self.edit_text(false, window, cx, |t| {
                        dbml_edit::rename_enum_value(t, &en, &old, value)
                    });
                } else {
                    window.push_notification(
                        crate::i18n::t("Valor de enum inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            EditTarget::NewEnumVal(en) if !value.is_empty() => {
                if ident {
                    self.edit_text(false, window, cx, |t| {
                        dbml_edit::add_enum_value(t, &en, value)
                    });
                } else {
                    window.push_notification(
                        crate::i18n::t("Valor de enum inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            EditTarget::NewJunction(left, right) => {
                let valid_name = value.is_empty()
                    || value.split('.').all(|seg| {
                        !seg.is_empty()
                            && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    });
                if valid_name {
                    self.create_junction_table(&left, &right, value, window, cx);
                } else {
                    window.push_notification(
                        crate::i18n::t("Nome de tabela inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            _ => {}
        }
    }
}
