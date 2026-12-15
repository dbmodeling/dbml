//! Comparar com um banco, migração SQL e "Trazer para o modelo" (#191): ações do shell sobre o
//! modo Comparar do canvas.

use super::edit_lock::EditLock;
use super::*;
use crate::canvas::DatabaseSource;

impl Shell {
    /// `true` comparando o modelo com um banco na aba atual.
    pub(super) fn comparing_database(&self, cx: &App) -> bool {
        self.doc()
            .is_some_and(|d| d.diagram.read(cx).diff_database().is_some())
    }

    /// Entra no modo Comparar com o catálogo já lido (`dbml`) como base.
    pub(super) fn start_database_diff(
        &mut self,
        dbml: &str,
        database: DatabaseSource,
        cx: &mut Context<Self>,
    ) {
        if !self.can_reimport_or_compare_drift() {
            return;
        }
        let base = dbml_analysis::analyze(dbml);
        self.with_diagram(cx, |d| d.start_database_diff(base, database));
        cx.notify();
    }

    /// Abre o preview da migração; fora do modo Comparar, compara antes com o `HEAD` do git.
    pub(super) fn generate_migration(
        &mut self,
        _: &GenerateMigration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.diff_active(cx) {
            self.toggle_diff_mode(&ToggleDiffMode, window, cx);
        }
        self.with_diagram(cx, Diagram::open_migration);
        cx.notify();
    }

    /// Script do preview aberto; sem ele, explica como chegar lá.
    fn open_migration_script(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, String)> {
        let script = self
            .doc()
            .and_then(|d| d.diagram.read(cx).migration_script());
        if script.is_none() {
            window.push_notification(
                crate::i18n::t(
                    "Não há script de migração aberto. Use \"Gerar migração SQL\" antes.",
                ),
                cx,
            );
        }
        script
    }

    pub(super) fn copy_migration(
        &mut self,
        _: &CopyMigration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((script, _)) = self.open_migration_script(window, cx) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(script));
        window.push_notification(crate::i18n::t("Script copiado"), cx);
    }

    pub(super) fn save_migration(
        &mut self,
        _: &SaveMigration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((script, suffix)) = self.open_migration_script(window, cx) else {
            return;
        };
        let suggested = format!("{}.{suffix}", self.export_stem());
        self.save_export(
            &suggested,
            crate::i18n::t("Migração SQL").to_owned(),
            move || Ok(script.into_bytes()),
            window,
            cx,
        );
    }

    pub(super) fn bring_diff_change(
        &mut self,
        _: &BringDiffChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.comparing_database(cx) {
            return;
        }
        let cursor = self.doc().and_then(|d| d.diagram.read(cx).diff_cursor());
        if cursor.is_none() {
            window.push_notification(
                crate::i18n::t(
                    "Escolha uma diferença na lista (N / Shift+N) para trazer ao modelo.",
                ),
                cx,
            );
            return;
        }
        self.bring_to_model(cursor, window, cx);
    }

    pub(super) fn bring_all_diff_changes(
        &mut self,
        _: &BringAllDiffChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bring_to_model(None, window, cx);
    }

    /// Leva para o DBML o que está no banco: um item do resumo ou tudo, num só undo.
    pub(super) fn bring_to_model(
        &mut self,
        item: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewer = self.collab_viewer_lock();
        if viewer {
            self.refuse_mutation(window, cx);
            return;
        }
        let Some(doc) = self.doc() else { return };
        let Some(changes) = doc.diagram.read(cx).changes_to_bring(item) else {
            return;
        };
        let text = doc.editor.read(cx).value().to_string();
        // Uma tabela escondida pelo erro pareceria faltar no modelo e entraria em duplicata.
        if super::documents::has_dbml_errors(&dbml_analysis::lint(&text)) {
            window.push_notification(
                crate::i18n::t(
                    "O documento atual tem erros de DBML. Corrija-os para trazer as mudanças.",
                ),
                cx,
            );
            return;
        }
        let new = dbml_edit::apply_diff(&text, &dbml_analysis::analyze(&text), &changes);
        if new == text {
            window.push_notification(
                crate::i18n::t("Não foi possível trazer esta mudança sozinha. Traga antes a tabela ou a coluna de que ela depende."),
                cx,
            );
            return;
        }
        self.edit_text_with(
            EditLock::from_state(false, viewer),
            false,
            window,
            cx,
            move |_| Some(new),
        );
        window.push_notification(crate::i18n::t("Modelo atualizado a partir do banco"), cx);
    }
}
