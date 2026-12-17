//! View-model state for the "Import SQL DDL…" modal (1:1 parity with `import-sql.ts`).

use sql_import::{ImportWarning, KnownTable, SqlDialect, import_sql_ddl_with_known_tables};

/// Guard limit matching the web modal (5 MB).
pub const MAX_IMPORT_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ImportSqlModel {
    pub dialect: SqlDialect,
    pub sql: String,
    /// Prévia do Insert: enxerga as tabelas do documento.
    pub dbml: String,
    /// DBML do Replace: o documento é descartado, então não há tabelas conhecidas.
    pub replace_dbml: String,
    pub warnings: Vec<ImportWarning>,
    /// Avisos da rodada do Replace (sem as tabelas do documento).
    pub replace_warnings: Vec<ImportWarning>,
    pub too_large: bool,
    pub confirm_replace: bool,
    known: Vec<KnownTable>,
}

impl ImportSqlModel {
    #[must_use]
    pub fn new(dialect: SqlDialect) -> Self {
        Self {
            dialect,
            sql: String::new(),
            dbml: String::new(),
            replace_dbml: String::new(),
            warnings: Vec::new(),
            replace_warnings: Vec::new(),
            too_large: false,
            confirm_replace: false,
            known: Vec::new(),
        }
    }

    /// Modelo para o modo Insert: as tabelas de `existing` (DBML do documento aberto) são alvos
    /// válidos de FK.
    #[must_use]
    pub fn with_existing(dialect: SqlDialect, existing: &str) -> Self {
        let mut model = Self::new(dialect);
        model.known = dbml_analysis::analyze(existing)
            .tables
            .iter()
            .map(KnownTable::from)
            .collect();
        model
    }

    pub fn set_dialect(&mut self, dialect: SqlDialect) {
        self.dialect = dialect;
        self.recompute();
    }

    pub fn set_sql(&mut self, sql: impl Into<String>) {
        self.sql = sql.into();
        self.confirm_replace = false;
        self.recompute();
    }

    pub fn recompute(&mut self) {
        if self.sql.len() > MAX_IMPORT_BYTES {
            self.too_large = true;
            self.dbml.clear();
            self.replace_dbml.clear();
            self.warnings.clear();
            self.replace_warnings.clear();
            return;
        }
        self.too_large = false;
        if self.sql.trim().is_empty() {
            self.dbml.clear();
            self.replace_dbml.clear();
            self.warnings.clear();
            self.replace_warnings.clear();
            return;
        }
        let outcome = import_sql_ddl_with_known_tables(&self.sql, self.dialect, &self.known);
        let replace = if self.known.is_empty() {
            outcome.clone()
        } else {
            import_sql_ddl_with_known_tables(&self.sql, self.dialect, &[])
        };
        self.replace_dbml = replace.dbml;
        self.replace_warnings = replace.warnings;
        self.dbml = outcome.dbml;
        self.warnings = outcome.warnings;
    }

    /// DBML da prévia: com o Replace pendente, o da rodada sem o documento.
    #[must_use]
    pub fn preview_dbml(&self) -> &str {
        if self.confirm_replace {
            &self.replace_dbml
        } else {
            &self.dbml
        }
    }

    /// Avisos da prévia: com o Replace pendente, os da rodada sem o documento.
    #[must_use]
    pub fn preview_warnings(&self) -> &[ImportWarning] {
        if self.confirm_replace {
            &self.replace_warnings
        } else {
            &self.warnings
        }
    }

    /// (tabelas, relações) da prévia, para o resumo do rodapé.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let n = |prefix: &str| {
            self.preview_dbml()
                .lines()
                .filter(|l| l.starts_with(prefix))
                .count()
        };
        (n("Table "), n("Ref"))
    }

    #[must_use]
    pub fn can_apply(&self) -> bool {
        !self.too_large && !self.sql.trim().is_empty() && !self.dbml.trim().is_empty()
    }

    #[must_use]
    pub fn build_merged_source(&self, existing: &str, replace: bool) -> String {
        if replace {
            return self.replace_dbml.clone();
        }
        if existing.trim().is_empty() {
            return self.dbml.clone();
        }
        let trimmed = existing.trim_end();
        format!("{trimmed}\n\n{}", self.dbml)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_model_recomputes_preview_on_dialect_change() {
        let mut model = ImportSqlModel::new(SqlDialect::Postgres);
        model.set_sql("CREATE TABLE users (id serial PRIMARY KEY);");
        assert!(model.dbml.contains("id integer [pk, increment]"));

        model.set_dialect(SqlDialect::Mysql);
        assert!(model.dbml.contains("id serial [pk]"));
    }

    #[test]
    fn import_model_counts_tables_and_refs() {
        let mut model = ImportSqlModel::new(SqlDialect::Postgres);
        model.set_sql(
            "CREATE TABLE a (id int PRIMARY KEY);\n\
             CREATE TABLE b (id int PRIMARY KEY, a_id int REFERENCES a(id));",
        );
        assert_eq!(model.counts(), (2, 1));
    }

    #[test]
    fn import_model_disables_apply_for_empty_or_huge_input() {
        let mut model = ImportSqlModel::new(SqlDialect::Sqlite);
        assert!(!model.can_apply());

        model.set_sql("   \n ");
        assert!(!model.can_apply());

        model.set_sql("a".repeat(MAX_IMPORT_BYTES + 1));
        assert!(model.too_large);
        assert!(!model.can_apply());
    }

    #[test]
    fn import_model_merges_insert_and_replace() {
        let mut model = ImportSqlModel::new(SqlDialect::Postgres);
        model.set_sql("CREATE TABLE b (id int);");
        let existing = "Table a {\n  id int\n}\n";

        assert_eq!(
            model.build_merged_source(existing, false),
            "Table a {\n  id int\n}\n\nTable b {\n  id int\n}\n"
        );
        assert_eq!(
            model.build_merged_source(existing, true),
            "Table b {\n  id int\n}\n"
        );
    }

    const EXISTING_ORDERS: &str = "Table orders {\n  id int [pk]\n}\n";
    const PAGAMENTOS_SQL: &str =
        "CREATE TABLE pagamentos (id SERIAL PRIMARY KEY, order_id INT REFERENCES orders(id));";

    #[test]
    fn import_model_keeps_fk_to_table_of_the_document_on_insert() {
        let mut model = ImportSqlModel::with_existing(SqlDialect::Postgres, EXISTING_ORDERS);
        model.set_sql(PAGAMENTOS_SQL);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        assert_eq!(model.counts(), (1, 1));
        assert!(model.dbml.contains("orders.id"), "{}", model.dbml);
        assert!(
            model
                .build_merged_source(EXISTING_ORDERS, false)
                .contains("orders.id")
        );
    }

    #[test]
    fn import_model_replace_ignores_tables_of_the_document() {
        let mut model = ImportSqlModel::with_existing(SqlDialect::Postgres, EXISTING_ORDERS);
        model.set_sql(PAGAMENTOS_SQL);
        let replaced = model.build_merged_source(EXISTING_ORDERS, true);
        assert!(!replaced.contains("orders"), "{replaced}");
    }

    #[test]
    fn import_model_replace_preview_shows_warnings_and_counts_without_document() {
        let mut model = ImportSqlModel::with_existing(SqlDialect::Postgres, EXISTING_ORDERS);
        model.set_sql(PAGAMENTOS_SQL);
        assert!(
            model.preview_warnings().is_empty(),
            "{:?}",
            model.preview_warnings()
        );
        assert_eq!(model.counts(), (1, 1));

        model.confirm_replace = true;
        assert_eq!(model.preview_warnings().len(), 1);
        assert_eq!(model.counts(), (1, 0));
        assert!(!model.preview_dbml().contains("orders"));
        // o Insert segue intacto
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    }

    #[test]
    fn import_model_without_document_warns_about_unknown_table() {
        let mut model = ImportSqlModel::new(SqlDialect::Postgres);
        model.set_sql(PAGAMENTOS_SQL);
        assert_eq!(model.warnings.len(), 1);
    }
}
