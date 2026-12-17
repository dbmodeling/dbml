//! Operações de criação, remoção, agrupamento, notas e cores sobre tabelas/colunas/enums.

use super::*;

impl Shell {
    pub(super) fn create_junction_table(
        &mut self,
        left: &str,
        right: &str,
        desired_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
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
        self.fk_pick = None;
    }

    pub(super) fn add_column_to(
        &mut self,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let name = dbml_edit::unique_column_name(&text, &table, "column");
        self.edit_text(false, window, cx, |t| {
            dbml_edit::add_column_text(t, &table, &name, "int")
        });
        self.inspector_open = true;
        self.open_col = Some((table.clone(), Some(name.clone())));
        self.fk_pick = None;
        self.start_edit(EditTarget::ColName(table, name.clone()), name, window, cx);
    }

    pub(super) fn new_table(&mut self, _: &NewTable, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        let name = dbml_edit::unique_table_name(&text, NEW_TABLE_NAME);
        self.edit_text(false, window, cx, |t| Some(dbml_edit::add_table(t, &name)));
        self.with_diagram(cx, |d| d.place_new(&name));
        self.inspector_open = true;
        self.open_col = Some((name.clone(), None));
        self.fk_pick = None;
        self.start_edit(EditTarget::Table(name.clone()), name, window, cx);
    }

    pub(super) fn new_enum(&mut self, _: &NewEnum, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_mutation(window, cx) {
            return;
        }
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
        if self.refuse_mutation(window, cx) {
            return;
        }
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
        self.delete_tables(&names, window, cx);
    }

    pub(super) fn delete_tables(
        &mut self,
        names: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        if flag == "fk" && on {
            self.start_fk_link(table, col, window, cx);
            return;
        }
        self.edit_text(false, window, cx, |t| {
            dbml_edit::set_column_flag(t, table, col, flag, on)
        });
    }

    /// Ligar FK (#239): infere o destino pelo nome; senão abre o seletor de tabelas no inspetor
    /// ou, sem candidatas, mostra a dica de arrastar. Nunca escolhe a primeira tabela sozinho.
    fn start_fk_link(
        &mut self,
        table: &str,
        col: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let text = doc.editor.read(cx).value().to_string();
        match dbml_edit::fk_target(&text, table, col) {
            dbml_edit::FkTarget::Inferred { .. } => {
                self.fk_pick = None;
                self.edit_text(false, window, cx, |t| {
                    dbml_edit::set_column_flag(t, table, col, "fk", true)
                });
            }
            dbml_edit::FkTarget::Ambiguous(candidates) => {
                self.fk_pick = Some((table.to_owned(), col.to_owned(), candidates));
                window.push_notification(
                    crate::i18n::t("Escolha a tabela de destino da FK · Esc cancela"),
                    cx,
                );
                cx.notify();
            }
            dbml_edit::FkTarget::Unavailable => {
                self.fk_pick = None;
                window.push_notification(
                    crate::i18n::t("Arraste da coluna até a tabela de destino para criar a FK"),
                    cx,
                );
            }
        }
    }

    /// Cria a FK `table.col` para a tabela escolhida no seletor (#239).
    pub(super) fn pick_fk_target(
        &mut self,
        table: &str,
        col: &str,
        to_table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fk_pick = None;
        self.edit_text(false, window, cx, |t| {
            dbml_edit::add_fk_ref(t, table, col, to_table)
        });
        cx.notify();
    }

    pub(super) fn cancel_fk_pick(&mut self, cx: &mut Context<Self>) {
        self.fk_pick = None;
        cx.notify();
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
