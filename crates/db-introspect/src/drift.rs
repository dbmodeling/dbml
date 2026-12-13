//! Drift: onde o catálogo de um banco diverge do modelo DBML, nos dois sentidos.
//!
//! Módulo puro: recebe o catálogo já lido. O caminho é `to_dbml_named` → `analyze` → projeção no
//! dialeto → `diff_schemas`, o mesmo da importação, para não haver uma segunda conversão.

use std::collections::BTreeSet;

use dbml_analysis::SqlDialect;
use dbml_analysis::migration::{
    MigrationError, MigrationScript, RenameHint, diff_for_database, migrate_database,
};
use schema::{Endpoint, Schema, SchemaDiff, Table};

use crate::constants::MIGRATION_CONTROL_TABLES;
use crate::{Dialect, Introspected, to_dbml_named};

/// Comparação entre um modelo e um banco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift {
    /// Diferença do modelo (base) para o banco (head): `Added` só existe no banco, e `Removed`,
    /// só no modelo.
    pub diff: SchemaDiff,
    /// Dialeto do banco.
    pub dialect: SqlDialect,
    /// O que do modelo entrou na comparação.
    model: Schema,
    /// O que do banco entrou na comparação, com os nomes reais das constraints.
    database: Schema,
}

impl Drift {
    /// Compara `model` com o catálogo `db`; ver [`Drift::between`].
    #[must_use]
    pub fn compare(
        model: &Schema,
        db: &Introspected,
        dialect: SqlDialect,
        schemas: &[String],
    ) -> Self {
        let database = dbml_analysis::analyze(&to_dbml_named(db));
        Self::between(model, database, dialect, schemas)
    }

    /// Compara `model` com `database`, o schema do DBML de [`to_dbml_named`].
    ///
    /// Só entram os `schemas` escolhidos ou, sem escolha, os que o modelo usa. As tabelas de
    /// controle de ferramentas de migração ficam de fora, a menos que o modelo as declare.
    #[must_use]
    pub fn between(
        model: &Schema,
        mut database: Schema,
        dialect: SqlDialect,
        schemas: &[String],
    ) -> Self {
        let mut model = model.clone();
        let default = default_schema(dialect);
        let of = |schema: Option<&str>| schema.unwrap_or(default).to_owned();

        let scope: BTreeSet<String> = if schemas.is_empty() {
            model
                .tables
                .iter()
                .map(|t| of(t.schema.as_deref()))
                .collect()
        } else {
            schemas.iter().cloned().collect()
        };
        // Sem tabelas no modelo não há escopo a deduzir: o banco inteiro é novidade.
        let in_scope = |schema: Option<&str>| scope.is_empty() || scope.contains(&of(schema));

        let declared: BTreeSet<String> = model.tables.iter().map(|t| t.name.clone()).collect();
        let is_control = |t: &Table| {
            MIGRATION_CONTROL_TABLES.contains(&t.name.as_str()) && !declared.contains(&t.name)
        };
        database
            .tables
            .retain(|t| in_scope(t.schema.as_deref()) && !is_control(t));
        // Sem schemas escolhidos o modelo entra inteiro: o escopo saiu dele.
        model.tables.retain(|t| in_scope(t.schema.as_deref()));
        for s in [&mut model, &mut database] {
            s.enums.retain(|e| in_scope(e.schema.as_deref()));
            let Schema { tables, refs, .. } = s;
            let has = |e: &Endpoint| {
                tables.iter().any(|t| {
                    t.name == e.table && of(t.schema.as_deref()) == of(e.schema.as_deref())
                })
            };
            refs.retain(|r| has(r.child_parent().0));
        }

        Self {
            diff: diff_for_database(&model, &database, dialect),
            dialect,
            model,
            database,
        }
    }

    /// `true` quando o banco está em dia com o modelo.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.diff.is_empty()
    }

    /// Migração que leva o banco ao estado do modelo.
    ///
    /// # Errors
    ///
    /// Falha se uma dica de renomeação não corresponder aos dois lados.
    pub fn migration(&self, renames: &[RenameHint]) -> Result<MigrationScript, MigrationError> {
        migrate_database(&self.database, &self.model, self.dialect, renames)
    }
}

/// Schema de um objeto sem qualificador, como o introspector o omite.
const fn default_schema(dialect: SqlDialect) -> &'static str {
    match dialect {
        SqlDialect::Postgres => "public",
        SqlDialect::SqlServer => "dbo",
        SqlDialect::Mysql | SqlDialect::Sqlite | SqlDialect::Oracle => "",
    }
}

impl From<Dialect> for SqlDialect {
    fn from(d: Dialect) -> Self {
        match d {
            Dialect::Postgres => Self::Postgres,
            Dialect::Mysql => Self::Mysql,
            Dialect::Sqlite => Self::Sqlite,
            Dialect::SqlServer => Self::SqlServer,
            Dialect::Oracle => Self::Oracle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, ForeignKey};
    use schema::{Change, TableChange};

    fn table(schema: Option<&str>, name: &str, cols: &[&str]) -> crate::Table {
        crate::Table {
            schema: schema.map(Into::into),
            name: name.into(),
            columns: cols
                .iter()
                .map(|c| Column {
                    name: (*c).into(),
                    ty: "int".into(),
                    not_null: false,
                    primary_key: false,
                    unique: false,
                    auto_increment: false,
                    default: None,
                    comment: None,
                    check: None,
                    unique_name: None,
                })
                .collect(),
            indexes: Vec::new(),
            comment: None,
            primary_key_name: None,
        }
    }

    fn compare(model: &str, db: &Introspected, schemas: &[&str]) -> Drift {
        let schemas: Vec<String> = schemas.iter().map(|s| (*s).to_owned()).collect();
        Drift::compare(
            &dbml_analysis::analyze(model),
            db,
            SqlDialect::Postgres,
            &schemas,
        )
    }

    #[test]
    fn a_column_only_in_the_database_is_added() {
        let db = Introspected {
            tables: vec![table(None, "users", &["id", "last_login"])],
            ..Introspected::default()
        };
        let d = compare("Table users {\n id int\n}\n", &db, &[]);
        let [TableChange::Modified(m)] = d.diff.tables.as_slice() else {
            panic!("{:?}", d.diff)
        };
        assert!(matches!(m.columns.as_slice(), [Change::Added(c)] if c.name == "last_login"));
        let up = d.migration(&[]).unwrap().render_up();
        assert!(up.contains("DROP COLUMN \"last_login\""), "{up}");
    }

    #[test]
    fn control_tables_are_ignored_unless_the_model_declares_them() {
        let db = Introspected {
            tables: vec![
                table(None, "_prisma_migrations", &["id"]),
                table(None, "schema_migrations", &["id"]),
                table(None, "users", &["id"]),
            ],
            ..Introspected::default()
        };
        assert!(compare("Table users {\n id int\n}\n", &db, &[]).is_empty());
        let declared = compare(
            "Table users {\n id int\n}\nTable schema_migrations {\n id bigint\n}\n",
            &db,
            &[],
        );
        assert_eq!(declared.diff.tables.len(), 1);
    }

    #[test]
    fn scope_is_what_the_model_uses_or_what_the_user_picked() {
        let db = Introspected {
            tables: vec![
                table(None, "users", &["id"]),
                table(Some("audit"), "log", &["id"]),
            ],
            refs: vec![ForeignKey {
                name: Some("log_fk".into()),
                from_schema: Some("audit".into()),
                from_table: "log".into(),
                from_cols: vec!["id".into()],
                to_schema: None,
                to_table: "users".into(),
                to_cols: vec!["id".into()],
                on_delete: None,
                on_update: None,
            }],
            ..Introspected::default()
        };
        let model = "Table public.users {\n id int\n}\n";
        assert!(compare(model, &db, &[]).is_empty());
        let both = compare(model, &db, &["public", "audit"]);
        assert_eq!(both.diff.tables.len(), 1);
        assert_eq!(both.diff.refs.len(), 1);
    }
}
