//! Edição: patches textuais do DBML, undo/redo, edição inline e ações sobre tabelas/colunas.

use super::*;

impl Shell {
    // ---- ações: editor ----

    pub(super) fn format_document(
        &mut self,
        _: &FormatDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        // modo Comparar é somente leitura: nenhuma ação da UI edita o DBML
        if self.diff_active(cx) {
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let text = doc.editor.read(cx).value().to_string();
        let Some(new) = f(&text).filter(|n| *n != text) else {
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
        diagram.update(cx, |d, cx| {
            d.apply_snapshot(
                schema,
                std::sync::Arc::unwrap_or_clone(snap.pos),
                snap.selected,
                snap.selected_enum,
                snap.multi,
            );
            d.set_edges(snap.edges);
            cx.notify();
        });
        if edges_changed && let Some(doc) = self.docs.get(self.active) {
            Self::save_edges(doc, cx);
        }
        self.schedule_autosave(self.active, window, cx);
        self.publish_recovery(cx);
        cx.notify();
    }

    pub(super) fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff_active(cx) {
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let cur = Self::snapshot_of(doc, cx);
        let Some(prev) = doc.history.undo(cur) else {
            return;
        };
        self.apply_snapshot(prev, window, cx);
    }

    pub(super) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff_active(cx) {
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let cur = Self::snapshot_of(doc, cx);
        let Some(next) = doc.history.redo(cur) else {
            return;
        };
        self.apply_snapshot(next, window, cx);
    }

    pub(super) fn start_edit(
        &mut self,
        target: EditTarget,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                    let new = value.clone();
                    self.edit_text(false, window, cx, |t| {
                        Some(dbml_edit::rename_table(t, &old, &new))
                    });
                    self.with_diagram(cx, |d| d.rename(&old, &value));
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
            EditTarget::Enum(old) if value != old => {
                if ident {
                    let new = value.clone();
                    self.edit_text(false, window, cx, |t| {
                        Some(dbml_edit::rename_enum(t, &old, &new))
                    });
                    self.with_diagram(cx, |d| d.rename_enum(&old, &value));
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
                        dbml_edit::rename_enum_value(t, &en, &old, &value)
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
                        dbml_edit::add_enum_value(t, &en, &value)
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
                    self.create_junction_table(&left, &right, &value, window, cx);
                } else {
                    window.push_notification(
                        crate::i18n::t("Nome de tabela inválido: use letras, números e _."),
                        cx,
                    );
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn create_junction_table(
        &mut self,
        left: &str,
        right: &str,
        desired_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let midpoint = doc.diagram.read(cx).midpoint_between(left, right);
        let created_name = dbml_edit::resolve_junction_name(&text, left, right, desired_name);
        self.edit_text(false, window, cx, |t| {
            dbml_edit::edit(
                t,
                &dbml_edit::Command::CreateJunctionTable {
                    left_table: left.to_owned(),
                    right_table: right.to_owned(),
                    junction_name: desired_name.to_owned(),
                },
            )
            .ok()
            .map(|p| p.apply(t))
        });
        self.with_diagram(cx, |d| match midpoint {
            Some(at) => d.place_new_at(&created_name, at),
            None => d.place_new(&created_name),
        });
        let active = self.active;
        self.save_layout(active, cx);
        self.inspector_open = true;
        self.open_col = Some((created_name, None));
    }

    pub(super) fn add_column_to(
        &mut self,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let name = dbml_edit::unique_column_name(&text, &table, "column");
        self.edit_text(false, window, cx, |t| {
            dbml_edit::add_column_text(t, &table, &name, "int")
        });
        self.inspector_open = true;
        self.open_col = Some((table.clone(), Some(name.clone())));
        self.start_edit(EditTarget::ColName(table, name.clone()), name, window, cx);
    }

    pub(super) fn new_table(&mut self, _: &NewTable, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let name = dbml_edit::unique_table_name(&text, NEW_TABLE_NAME);
        self.edit_text(false, window, cx, |t| Some(dbml_edit::add_table(t, &name)));
        self.with_diagram(cx, |d| d.place_new(&name));
        self.inspector_open = true;
        self.open_col = Some((name.clone(), None));
        self.start_edit(EditTarget::Table(name.clone()), name, window, cx);
    }

    pub(super) fn new_enum(&mut self, _: &NewEnum, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let name = dbml_edit::unique_enum_name(&text, "enum_type");
        self.edit_text(false, window, cx, |t| Some(dbml_edit::add_enum(t, &name)));
        self.with_diagram(cx, |d| d.place_new_enum(&name));
        self.inspector_open = true;
        self.start_edit(EditTarget::Enum(name.clone()), name, window, cx);
    }

    pub(super) fn delete_selection(
        &mut self,
        _: &DeleteSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        if let Some((from, to)) = doc.diagram.read(cx).selected_ref().cloned() {
            self.edit_text(false, window, cx, |t| {
                Some(dbml_edit::delete_ref(t, (&from.0, &from.1), (&to.0, &to.1)))
            });
            self.with_diagram(cx, crate::canvas::Diagram::deselect);
            return;
        }
        if let Some(en) = doc.diagram.read(cx).selected_enum().map(|e| e.name.clone()) {
            self.edit_text(false, window, cx, |t| Some(dbml_edit::delete_enum(t, &en)));
            self.with_diagram(cx, crate::canvas::Diagram::deselect);
            return;
        }
        let names = doc.diagram.read(cx).selection();
        if names.is_empty() {
            return;
        }
        self.edit_text(false, window, cx, |t| {
            Some(
                names
                    .iter()
                    .fold(t.to_string(), |acc, n| dbml_edit::delete_table(&acc, n)),
            )
        });
        self.with_diagram(cx, crate::canvas::Diagram::deselect);
    }

    pub(super) fn rename_selected(
        &mut self,
        _: &RenameSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        if let Some(t) = doc.diagram.read(cx).selected().map(|t| t.name.clone()) {
            self.inspector_open = true;
            self.start_edit(EditTarget::Table(t.clone()), t, window, cx);
        } else if let Some(en) = doc.diagram.read(cx).selected_enum().map(|e| e.name.clone()) {
            self.inspector_open = true;
            self.start_edit(EditTarget::Enum(en.clone()), en, window, cx);
        }
    }

    pub(super) fn toggle_flag(
        &mut self,
        table: &str,
        col: &str,
        flag: &'static str,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if flag == "fk" && !on {
            // Desligar FK remove a relação (e a coluna FK vinculada)
            if let Some(doc) = self.doc() {
                let target_ref = doc
                    .diagram
                    .read(cx)
                    .schema()
                    .refs
                    .iter()
                    .find(|r| r.from.qualified_table() == table && r.from.column == col)
                    .map(|r| (r.to.qualified_table(), r.to.column.clone()));
                if let Some((to_t, to_c)) = target_ref {
                    self.edit_text(false, window, cx, |t| {
                        Some(dbml_edit::delete_ref(t, (table, col), (&to_t, &to_c)))
                    });
                    return;
                }
            }
        }
        self.edit_text(false, window, cx, |t| {
            dbml_edit::set_column_flag(t, table, col, flag, on)
        });
    }

    pub(super) fn group_selection(
        &mut self,
        _: &GroupSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let names = doc.diagram.read(cx).selection();
        if names.is_empty() {
            window.push_notification(
                crate::i18n::t("Selecione tabelas (Shift+clique) para agrupar."),
                cx,
            );
            return;
        }
        self.edit_text(true, window, cx, |t| {
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            Some(dbml_edit::group_tables(
                t,
                &refs,
                &dbml_edit::next_group_name(t),
            ))
        });
    }

    pub(super) fn ungroup_selection(
        &mut self,
        _: &UngroupSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let names = doc.diagram.read(cx).selection();
        self.edit_text(true, window, cx, |t| {
            Some(
                names
                    .iter()
                    .fold(t.to_string(), |acc, n| dbml_edit::ungroup_table(&acc, n)),
            )
        });
    }

    /// Move a coluna uma posição (`delta` -1/+1) dentro da tabela, com undo.
    pub(super) fn move_column(
        &mut self,
        table: &str,
        col: &str,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_text(false, window, cx, |t| {
            patched(t, dbml_edit::move_column(t, table, col, delta))
        });
    }

    pub(super) fn duplicate_table(
        &mut self,
        _: &DuplicateTable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let Some(src) = doc
            .diagram
            .read(cx)
            .selected()
            .map(schema::Table::qualified_name)
        else {
            return;
        };
        let mut copy = None;
        self.edit_text(false, window, cx, |t| {
            let (patch, name) = dbml_edit::duplicate_table(t, &src).ok()?;
            copy = Some(name);
            Some(patch.apply(t))
        });
        let Some(copy) = copy else { return };
        // a cópia nasce deslocada da original; apply_snapshot posiciona e seleciona
        self.with_diagram(cx, |d| {
            let mut pos = d.positions().clone();
            if let Some(&(x, y)) = pos.get(&src) {
                pos.insert(copy.clone(), (x + 32., y + 32.));
            }
            let schema = d.schema().clone();
            d.apply_snapshot(schema, pos, Some(copy), None, Vec::new());
        });
    }

    pub(super) fn reveal_in_dbml(
        &mut self,
        _: &RevealInDbml,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let Some(name) = doc
            .diagram
            .read(cx)
            .selected()
            .map(schema::Table::qualified_name)
        else {
            return;
        };
        let text = doc.editor.read(cx).value().to_string();
        let Some(range) = dbml_edit::table_range(&text, &name) else {
            return;
        };
        if !self.editor_open {
            self.code_only = false; // abre em Split, não em Code
        }
        self.reveal(range.start, window, cx);
    }

    pub(super) fn edit_table_note(
        &mut self,
        _: &EditTableNote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let Some((qname, note)) = doc
            .diagram
            .read(cx)
            .selected()
            .map(|t| (t.qualified_name(), t.note.clone().unwrap_or_default()))
        else {
            return;
        };
        self.inspector_open = true;
        self.start_edit(EditTarget::TableNote(qname), note, window, cx);
    }

    pub(super) fn assign_group(
        &mut self,
        table: &str,
        group: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_text(true, window, cx, |t| {
            Some(dbml_edit::group_tables(t, &[table], group))
        });
    }

    pub(super) fn set_color(
        &mut self,
        table: &str,
        color: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_text(false, window, cx, |t| {
            dbml_edit::set_table_color(t, table, color)
        });
    }
}

/// Texto resultante de um patch do `dbml-edit`; erro vira `None` (no-op = texto igual).
pub(super) fn patched(
    text: &str,
    patch: Result<dbml_edit::Patch, dbml_edit::EditError>,
) -> Option<String> {
    patch.ok().map(|p| p.apply(text))
}
