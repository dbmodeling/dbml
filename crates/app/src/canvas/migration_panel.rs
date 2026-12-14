//! Preview da migração SQL dentro do painel do modo Comparar: dialeto, up/down, avisos,
//! renomeações e o script. O script é gerado dos esquemas da sessão; nada é executado aqui.

use crate::actions::{self, *};
use crate::constants::{
    DIFF_PANEL_MAX_H_PX, DIFF_PANEL_PAD_PX, ID_DIFF_COMPARE_ACTION_PREFIX, ID_MIGRATION_BACK,
    ID_MIGRATION_COPY, ID_MIGRATION_DIALECT_PREFIX, ID_MIGRATION_DIRECTION_PREFIX,
    ID_MIGRATION_RENAME_PREFIX, ID_MIGRATION_SAVE, ID_MIGRATION_SQL, ID_MIGRATION_WARNINGS,
    MIGRATION_BTN_H_PX, MIGRATION_WARNINGS_MAX_H_PX,
};
use crate::glass::{FONT_MONO, Glass, TEXT_XS};
use db_introspect::Drift;
use dbml_analysis::SqlDialect;
use dbml_analysis::migration::{MigrationScript, RenameHint, Warning, WarningCode, migrate};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use schema::{Schema, SchemaDiff};

use super::diff_mode::DiffSession;
use super::{Diagram, DiagramEvent};

/// Banco comparado com o modelo. Só o que identifica o alvo: nunca usuário, senha ou URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseSource {
    /// `postgres://host:porta/banco` ou o nome do arquivo `SQLite`.
    pub label: String,
    pub dialect: SqlDialect,
    /// Schemas escolhidos; vazio = os que o modelo usa.
    pub schemas: Vec<String>,
}

/// Preview aberto no painel.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct MigrationState {
    pub(super) dialect: SqlDialect,
    pub(super) down: bool,
    pub(super) renames: Vec<RenameHint>,
    /// Script, ou a mensagem (já traduzida) de por que não dá para gerar.
    pub(super) outcome: Result<MigrationScript, String>,
}

impl MigrationState {
    /// Texto do sentido escolhido; `None` sem script ou sem mudanças no banco.
    pub(super) fn script(&self) -> Option<String> {
        let script = self.outcome.as_ref().ok().filter(|s| !s.is_empty())?;
        Some(if self.down {
            script.render_down()
        } else {
            script.render_up()
        })
    }

    fn warnings(&self) -> &[Warning] {
        match &self.outcome {
            Ok(script) if self.down => &script.down_warnings,
            Ok(script) => &script.warnings,
            Err(_) => &[],
        }
    }
}

const DIALECTS: [(SqlDialect, &str); 5] = [
    (SqlDialect::Postgres, "PostgreSQL"),
    (SqlDialect::Mysql, "MySQL"),
    (SqlDialect::Sqlite, "SQLite"),
    (SqlDialect::SqlServer, "SQL Server"),
    (SqlDialect::Oracle, "Oracle"),
];

/// Diferença da base para o modelo; com banco, tolera os sinônimos do dialeto.
pub(super) fn session_diff(
    base: &Schema,
    model: &Schema,
    database: Option<&DatabaseSource>,
) -> SchemaDiff {
    database.map_or_else(
        || schema::diff_schemas(base, model),
        |db| {
            Drift::between(model, base.clone(), db.dialect, &db.schemas)
                .diff
                .inverted()
        },
    )
}

fn generate(
    base: &Schema,
    model: &Schema,
    database: Option<&DatabaseSource>,
    dialect: SqlDialect,
    renames: &[RenameHint],
) -> Result<MigrationScript, String> {
    match database {
        Some(db) => Drift::between(model, base.clone(), db.dialect, &db.schemas).migration(renames),
        None => migrate(base, model, dialect, renames),
    }
    .map_err(|e| e.to_string())
}

/// Texto traduzido de um aviso.
pub(super) fn warning_text(w: &Warning) -> String {
    let text = match w.code {
        WarningCode::TableDropped => "Remove a tabela {} com todas as linhas.",
        WarningCode::ColumnDropped => "Remove a coluna {} com os dados dela.",
        WarningCode::TypeNarrowed => "Estreita o tipo de {}: valores atuais podem não caber.",
        WarningCode::NotNullWithoutDefault => {
            "{} passa a ser not null sem default: falha se houver linhas sem valor."
        }
        WarningCode::EnumValueRemoved => {
            "Remove o valor de enum {}: as linhas que o usam ficam inválidas."
        }
        WarningCode::PossibleRename => "Parece uma renomeação: {}",
        WarningCode::Unsupported => "O dialeto não muda o auto-incremento de {}: faça à mão.",
        WarningCode::TableRebuilt => {
            "Recria a tabela {}: os triggers e os índices parciais dela se perdem."
        }
        WarningCode::CheckBlocksRename => {
            "Renomear {} falha se um check do banco usar a coluna: remova-o antes."
        }
        WarningCode::NeedsEmptyColumn => {
            "Muda o tipo de {}: o Oracle só aceita com a coluna vazia."
        }
    };
    let target = if w.code == WarningCode::PossibleRename {
        w.target.replace('=', " → ")
    } else {
        w.target.clone()
    };
    crate::i18n::t(text).replace("{}", &target)
}

impl Diagram {
    /// Banco da comparação em curso, se a base veio de um.
    pub fn diff_database(&self) -> Option<&DatabaseSource> {
        self.diff.as_ref()?.database.as_ref()
    }

    /// Compara com um banco já lido; `base` é o esquema do catálogo.
    pub fn start_database_diff(&mut self, base: Schema, database: DatabaseSource) {
        // um `git show` em andamento não pode sobrescrever esta base
        self.diff_ticket += 1;
        self.migration_pending = false;
        self.enter_diff(crate::git_base::BaseState::Ready(base), Some(database));
    }

    /// O texto atual tem erros de DBML: o esquema está incompleto e não serve para migrar.
    pub fn set_has_errors(&mut self, has_errors: bool) {
        if std::mem::replace(&mut self.has_errors, has_errors) != has_errors {
            self.refresh_migration();
        }
    }

    /// Abre o preview; com a base ainda carregando, abre quando ela chegar.
    pub fn open_migration(&mut self) {
        let dialect = self
            .diff_database()
            .map_or(self.migration_dialect, |db| db.dialect);
        self.migration_pending = self
            .diff
            .as_ref()
            .is_some_and(|s| matches!(s.base, crate::git_base::BaseState::Loading(_)));
        if self.diff.as_ref().is_some_and(|s| s.base.ready().is_some()) {
            self.set_migration(dialect, false, Vec::new());
        }
    }

    /// Fecha o preview; `false` se não havia um aberto.
    pub fn close_migration(&mut self) -> bool {
        self.diff
            .as_mut()
            .is_some_and(|s| s.migration.take().is_some())
    }

    fn set_migration(&mut self, dialect: SqlDialect, down: bool, renames: Vec<RenameHint>) {
        let has_errors = self.has_errors;
        let Some(session) = &mut self.diff else {
            return;
        };
        let Some(base) = session.base.ready() else {
            return;
        };
        let outcome = if has_errors {
            Err(crate::i18n::t(
                "O documento atual tem erros de DBML. Corrija-os para gerar a migração.",
            )
            .to_owned())
        } else {
            generate(
                base,
                &self.schema,
                session.database.as_ref(),
                dialect,
                &renames,
            )
        };
        session.migration = Some(MigrationState {
            dialect,
            down,
            renames,
            outcome,
        });
    }

    /// O modelo mudou com o preview aberto: gera de novo. Uma renomeação que não vale mais é
    /// descartada.
    pub(super) fn refresh_migration(&mut self) {
        let Some(m) = self.diff.as_ref().and_then(|s| s.migration.clone()) else {
            return;
        };
        let had_renames = !m.renames.is_empty();
        self.set_migration(m.dialect, m.down, m.renames);
        let failed = self
            .diff
            .as_ref()
            .and_then(|s| s.migration.as_ref())
            .is_some_and(|m| m.outcome.is_err());
        if failed && had_renames && !self.has_errors {
            self.set_migration(m.dialect, m.down, Vec::new());
        }
    }

    fn update_migration(&mut self, f: impl FnOnce(&mut MigrationState)) {
        let Some(mut m) = self.diff.as_ref().and_then(|s| s.migration.clone()) else {
            return;
        };
        f(&mut m);
        self.migration_dialect = m.dialect;
        self.set_migration(m.dialect, m.down, m.renames);
    }

    /// Declara (ou desfaz) que uma remoção e uma criação são uma renomeação.
    pub(super) fn toggle_rename(&mut self, hint: &RenameHint) {
        self.update_migration(|m| {
            if m.renames.contains(hint) {
                m.renames.retain(|r| r != hint);
            } else {
                m.renames.push(hint.clone());
            }
        });
    }

    /// Script do preview aberto e o nome de arquivo sugerido (sem o prefixo do esquema).
    pub fn migration_script(&self) -> Option<(String, String)> {
        let m = self.diff.as_ref()?.migration.as_ref()?;
        let direction = if m.down { "down" } else { "up" };
        Some((
            m.script()?,
            format!("migration.{}.{direction}.sql", m.dialect),
        ))
    }

    /// Mudança a levar para o modelo, do modelo para o banco: um item do resumo ou, sem `ix`,
    /// todas. `None` fora da comparação com um banco.
    pub fn changes_to_bring(&self, ix: Option<usize>) -> Option<SchemaDiff> {
        let session = self.diff.as_ref()?;
        let (base, database) = (session.base.ready()?, session.database.as_ref()?);
        let diff = match ix {
            Some(ix) => session.view.items.get(ix)?.change.clone(),
            None => session_diff(base, &self.schema, Some(database)),
        };
        Some(diff.inverted())
    }

    /// Item do resumo em foco (teclado).
    pub fn diff_cursor(&self) -> Option<usize> {
        self.diff.as_ref()?.cursor
    }

    /// Botão do painel: foco por Tab, Enter/Espaço e rótulo para leitor de tela.
    pub(super) fn panel_btn(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on: bool,
        g: &Glass,
    ) -> Stateful<Div> {
        let label: SharedString = label.into();
        let (hover, focus) = (g.hover, g.accent);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .focusable()
            .tab_stop(true)
            .flex_none()
            .h(px(MIGRATION_BTN_H_PX))
            .px(px(DIFF_PANEL_PAD_PX))
            .flex()
            .items_center()
            .rounded(px(DIFF_PANEL_PAD_PX / 2.))
            .border_1()
            .border_color(if on { g.accent } else { g.edge_soft })
            .bg(if on { g.selected } else { g.input })
            .text_size(TEXT_XS)
            .text_color(if on { g.text } else { g.text_muted })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus(move |s| s.border_color(focus))
            .child(label)
    }

    /// Ações do resumo: gerar a migração e, com banco, trazer tudo para o modelo.
    pub(super) fn diff_actions(d: &DiffSession, g: &Glass) -> Div {
        let btn = |ix: usize, label: &'static str, action: Box<dyn Action>| {
            let tip = action.boxed_clone();
            Self::panel_btn(
                (ID_DIFF_COMPARE_ACTION_PREFIX, ix),
                crate::i18n::t(label),
                false,
                g,
            )
            .tooltip(move |window, cx| {
                Tooltip::new(crate::i18n::t(label))
                    .action(tip.as_ref(), Some(actions::CTX))
                    .build(window, cx)
            })
            .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        div()
            .pt(px(DIFF_PANEL_PAD_PX))
            .flex()
            .flex_wrap()
            .gap(px(DIFF_PANEL_PAD_PX / 2.))
            .child(btn(0, "Gerar migração", Box::new(GenerateMigration)))
            .when(d.database.is_some(), |r| {
                r.child(btn(
                    1,
                    "Trazer tudo para o modelo",
                    Box::new(BringAllDiffChanges),
                ))
            })
    }

    /// Corpo do painel com o preview aberto.
    pub(super) fn migration_body(
        m: &MigrationState,
        fixed_dialect: bool,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = crate::i18n::t;
        let row = || div().flex().flex_wrap().gap(px(DIFF_PANEL_PAD_PX / 2.));
        let directions = [(false, "Aplicar (up)"), (true, "Desfazer (down)")];
        let body = div()
            .pt(px(DIFF_PANEL_PAD_PX))
            .flex()
            .flex_col()
            .gap(px(DIFF_PANEL_PAD_PX))
            .child(row().child(
                Self::panel_btn(ID_MIGRATION_BACK, t("Voltar às diferenças"), false, g).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.close_migration();
                        cx.notify();
                    }),
                ),
            ))
            .when(!fixed_dialect, |b| {
                b.child(row().children(DIALECTS.iter().enumerate().map(
                    |(ix, &(dialect, label))| {
                        Self::panel_btn(
                            (ID_MIGRATION_DIALECT_PREFIX, ix),
                            label,
                            m.dialect == dialect,
                            g,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_migration(|m| m.dialect = dialect);
                            cx.notify();
                        }))
                    },
                )))
            })
            .child(row().children(directions.map(|(down, label)| {
                Self::panel_btn(
                    (ID_MIGRATION_DIRECTION_PREFIX, usize::from(down)),
                    t(label),
                    m.down == down,
                    g,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_migration(|m| m.down = down);
                    cx.notify();
                }))
            })));
        if let Err(message) = &m.outcome {
            return body.child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(g.danger)
                    .child(message.clone()),
            );
        }
        let notes = Self::migration_notes(m, g, cx);
        let body = body.children(notes);
        let Some(script) = m.script() else {
            return body.child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(g.text_muted)
                    .child(t("Nada muda no banco: não há o que migrar.")),
            );
        };
        body.child(
            row()
                .child(
                    Self::panel_btn(ID_MIGRATION_COPY, t("Copiar"), false, g).on_click(
                        |_, window, cx| window.dispatch_action(Box::new(CopyMigration), cx),
                    ),
                )
                .child(
                    Self::panel_btn(ID_MIGRATION_SAVE, t("Salvar .sql"), false, g).on_click(
                        |_, window, cx| window.dispatch_action(Box::new(SaveMigration), cx),
                    ),
                ),
        )
        .child(
            div()
                .id(ID_MIGRATION_SQL)
                .role(Role::Region)
                .aria_label(t("Script SQL"))
                .max_h(px(DIFF_PANEL_MAX_H_PX / 2.))
                .overflow_scroll()
                .p(px(DIFF_PANEL_PAD_PX))
                .rounded(px(DIFF_PANEL_PAD_PX / 2.))
                .bg(g.input)
                .font_family(FONT_MONO)
                .text_size(TEXT_XS)
                .text_color(g.text)
                .whitespace_nowrap()
                .child(script),
        )
    }

    /// Renomeações declaradas e avisos do sentido escolhido.
    fn migration_notes(
        m: &MigrationState,
        g: &Glass,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let t = crate::i18n::t;
        let declared = m.renames.iter().filter(|_| !m.down).map(|r| {
            (
                t("Renomeado: {}").replace("{}", &format!("{} → {}", r.from, r.to)),
                g.ok,
                Some((r.clone(), true)),
            )
        });
        let warned = m
            .warnings()
            .iter()
            // a renomeação se declara uma vez só, no sentido do up
            .filter(|w| !m.down || w.code != WarningCode::PossibleRename)
            .map(|w| {
                let hint = (w.code == WarningCode::PossibleRename)
                    .then(|| w.target.parse::<RenameHint>().ok())
                    .flatten()
                    .map(|h| (h, false));
                let color = if w.code.is_destructive() {
                    g.danger
                } else {
                    g.warning
                };
                (warning_text(w), color, hint)
            });
        let notes: Vec<_> = declared.chain(warned).collect();
        if notes.is_empty() {
            return None;
        }
        let rows = notes
            .into_iter()
            .enumerate()
            .map(|(ix, (text, color, hint))| {
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(DIFF_PANEL_PAD_PX / 2.))
                    .child(div().text_color(color).child(text))
                    .children(hint.map(|(hint, on)| {
                        let label = if on {
                            "Desfazer renomeação"
                        } else {
                            "Foi renomeado"
                        };
                        Self::panel_btn((ID_MIGRATION_RENAME_PREFIX, ix), t(label), on, g).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_rename(&hint);
                                cx.notify();
                            }),
                        )
                    }))
            });
        Some(
            div()
                .id(ID_MIGRATION_WARNINGS)
                .role(Role::Region)
                .aria_label(t("Avisos da migração"))
                .max_h(px(MIGRATION_WARNINGS_MAX_H_PX))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(DIFF_PANEL_PAD_PX / 2.))
                .text_size(TEXT_XS)
                .children(rows),
        )
    }

    /// Pede ao shell que leve o item `ix` do banco para o DBML.
    pub(super) fn request_bring(ix: usize, cx: &mut Context<Self>) {
        cx.emit(DiagramEvent::BringToModel(Some(ix)));
    }
}
