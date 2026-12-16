//! Edição básica no canvas pelo shell: área de transferência, duplicar, alinhar e nível de detalhe.

use super::*;

/// Avisos curtos (chaves do catálogo i18n).
pub(super) const NOTICE_NOTHING_TO_COPY: &str = "Selecione tabelas no canvas para copiar.";
pub(super) const NOTICE_NO_TABLE_IN_CLIPBOARD: &str =
    "A área de transferência não tem nenhuma tabela DBML.";
pub(super) const NOTICE_ARRANGE_MIN: &str = "Selecione ao menos {} tabelas para esta ação.";

impl Shell {
    /// DBML das tabelas selecionadas, como vai para a área de transferência.
    pub(super) fn selected_tables_dbml(&self, cx: &App) -> Option<String> {
        let doc = self.doc()?;
        let names = doc.diagram.read(cx).selection();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        dbml_edit::copy_tables(doc.editor.read(cx).value().as_ref(), &names)
    }

    /// Copia a seleção para a área de transferência do sistema; avisa e devolve `false` se não há
    /// o que copiar.
    fn copy_selection(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(dbml) = self.selected_tables_dbml(cx) else {
            window.push_notification(crate::i18n::t(NOTICE_NOTHING_TO_COPY), cx);
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(dbml));
        true
    }

    pub(super) fn copy_tables(
        &mut self,
        _: &CopyTables,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selection(window, cx);
    }

    pub(super) fn cut_tables(
        &mut self,
        _: &CutTables,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) || !self.copy_selection(window, cx) {
            return;
        }
        let Some(doc) = self.doc() else { return };
        let names = doc.diagram.read(cx).selection();
        self.delete_tables(&names, window, cx);
    }

    pub(super) fn paste_tables(
        &mut self,
        _: &PasteTables,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let clip = cx.read_from_clipboard().and_then(|item| item.text());
        self.paste_dbml(clip.as_deref().unwrap_or_default(), window, cx);
    }

    /// Cola as tabelas de `clip`; texto sem tabela só avisa, sem mudar nada.
    pub(super) fn paste_dbml(&mut self, clip: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.insert_tables(|t| dbml_edit::paste_tables(t, clip), window, cx) {
            window.push_notification(crate::i18n::t(NOTICE_NO_TABLE_IN_CLIPBOARD), cx);
        }
    }

    pub(super) fn duplicate_tables(
        &mut self,
        _: &DuplicateTable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.doc() else { return };
        let names = doc.diagram.read(cx).selection();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.insert_tables(|t| dbml_edit::duplicate_tables(t, &names), window, cx);
    }

    /// Insere tabelas no texto, posiciona e seleciona as novas em um único passo de desfazer.
    /// Devolve `false` se nenhuma entrou.
    fn insert_tables(
        &mut self,
        insert: impl FnOnce(&str) -> Option<dbml_edit::PastedTables>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(doc) = self.doc() else { return false };
        let before = doc.diagram.read(cx).positions().clone();
        let mut created = Vec::new();
        self.edit_text(false, window, cx, |t| {
            let pasted = insert(t)?;
            created = pasted.tables;
            Some(pasted.text)
        });
        if created.is_empty() {
            return false;
        }
        self.with_diagram(cx, |d| d.place_copies(&created, &before));
        // em sala, os demais participantes recebem a posição das tabelas novas
        if let Some(doc) = self.doc()
            && self.collab_owns(doc.id)
            && self.collab_bridge.can_publish()
        {
            let pos = doc.diagram.read(cx).positions_snapshot();
            for (_, name) in &created {
                if let Some(&(x, y)) = pos.get(name) {
                    self.collab_bridge.push_local_table_pos(
                        name.clone(),
                        f64::from(x),
                        f64::from(y),
                    );
                }
            }
        }
        true
    }

    pub(super) fn select_all_tables(
        &mut self,
        _: &SelectAllTables,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_diagram(cx, Diagram::select_all_tables);
    }

    pub(super) fn arrange_tables(
        &mut self,
        action: &ArrangeTables,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let how = action.0;
        let Some(doc) = self.doc() else { return };
        let enough = doc.diagram.update(cx, |d, cx| d.arrange_selection(how, cx));
        if !enough {
            let min = crate::canvas::arrange_min(how).to_string();
            window.push_notification(crate::i18n::t(NOTICE_ARRANGE_MIN).replace("{}", &min), cx);
        }
    }

    pub(super) fn cycle_detail(
        &mut self,
        _: &CycleDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.next_detail(false, window, cx);
    }

    pub(super) fn cycle_all_detail(
        &mut self,
        _: &CycleAllDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.next_detail(true, window, cx);
    }

    /// "Grupo: recolher/expandir" (`Shift+K`): alterna os grupos da seleção. O passo de desfazer,
    /// o sidecar e a sala vêm do canvas (`take_collapse_change`).
    pub(super) fn toggle_group_collapse(
        &mut self,
        _: &ToggleGroupCollapse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_collapse_edit(window, cx, crate::canvas::Diagram::toggle_selected_groups);
    }

    /// "Grupos: recolher todos".
    pub(super) fn collapse_all_groups(
        &mut self,
        _: &CollapseAllGroups,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_collapse_edit(window, cx, |d| d.set_all_groups_collapsed(true));
    }

    /// "Grupos: expandir todos".
    pub(super) fn expand_all_groups(
        &mut self,
        _: &ExpandAllGroups,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_collapse_edit(window, cx, |d| d.set_all_groups_collapsed(false));
    }

    fn apply_collapse_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut crate::canvas::Diagram) -> bool,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        if let Some(doc) = self.docs.get(self.active) {
            doc.diagram.update(cx, |d, cx| {
                if edit(d) {
                    cx.notify();
                }
            });
        }
    }

    pub(super) fn toggle_grid_snap(
        &mut self,
        _: &ToggleGridSnap,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self.docs.get(self.active) {
            doc.diagram.update(cx, |d, cx| {
                d.toggle_grid_snap();
                cx.notify();
            });
            cx.notify();
        }
    }

    fn apply_detail_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut crate::canvas::Diagram) -> bool,
    ) {
        if self.refuse_mutation(window, cx) {
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let before = Self::snapshot_of(doc, cx);
        let changed = doc.diagram.update(cx, |d, cx| {
            let changed = edit(d);
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            let doc_id = doc.id;
            let detail = doc.diagram.read(cx).detail().clone();
            doc.history.push(before);
            self.save_active_detail(cx);
            self.publish_collab_detail(doc_id, &detail);
            cx.notify();
        }
    }

    /// Alterna o nível de detalhe da seleção (ou do padrão do diagrama quando `all` é `true`).
    fn next_detail(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_detail_edit(window, cx, |d| d.cycle_detail(all));
    }

    /// Define diretamente o nível padrão do diagrama.
    pub(super) fn set_diagram_detail(
        &mut self,
        level: schema::DetailLevel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_detail_edit(window, cx, |d| d.set_diagram_detail(level));
    }

    /// Define diretamente o nível de detalhe de uma tabela.
    pub(super) fn set_table_detail(
        &mut self,
        table: &str,
        level: schema::DetailLevel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_detail_edit(window, cx, |d| d.set_table_detail(table, level));
    }

    /// Remove o override explícito de uma tabela, voltando ao padrão do diagrama.
    pub(super) fn clear_table_detail(
        &mut self,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_detail_edit(window, cx, |d| d.clear_table_detail(table));
    }

    /// Grava no sidecar o nível de detalhe da aba ativa.
    pub(super) fn save_active_detail(&self, cx: &App) {
        if let Some(doc) = self.doc() {
            Self::save_detail(doc, self.collab_blocks_disk(doc.id), cx);
        }
    }

    pub(super) fn open_context_menu(
        &mut self,
        _: &OpenContextMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self.doc() {
            doc.diagram
                .update(cx, |d, cx| d.open_keyboard_menu(window, cx));
        }
    }
}
