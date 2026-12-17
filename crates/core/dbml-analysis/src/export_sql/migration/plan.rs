//! Instruções de migração para os dialetos com `ALTER TABLE` completo: Postgres, MySQL,
//! SQL Server e Oracle. O SQLite fica em `sqlite`.

use std::collections::{BTreeSet, HashSet};

use schema::{
    Change, Column, EnumChange, EnumDef, EnumModified, IndexDef, Ref, Schema, SchemaDiff, Table,
    TableChange, TableModified, naming,
};

use super::super::dialect::SqlDialect;
use super::super::emit::{
    write_alter_fk, write_create_enum, write_create_index, write_create_schema, write_create_table,
    write_default_clause, write_identity, write_index_cols, write_primary_key_name,
};
use super::super::graph::topological_order;
use super::super::types::{
    EnumLookup, column_check_name, write_column_type, write_default_literal, write_qualified_ident,
    write_single_ident, write_sql_string,
};
use super::prepare::index_columns;
use super::rename::Rename;
use super::{Stmt, Warning, WarningCode};

/// Sufixo do enum antigo enquanto as colunas passam para o novo.
const OLD_ENUM_SUFFIX: &str = "__old";

pub(super) use super::super::types::{CheckNames, TableKey};

/// Tudo que um plano precisa saber de uma direção da migração.
pub(super) struct Input<'a> {
    /// Estado atual do banco, já com os nomes novos das renomeações.
    pub base: &'a Schema,
    /// Estado desejado.
    pub head: &'a Schema,
    /// `head` antes de alinhar com a base: guarda as notas, que o `MODIFY` do MySQL apagaria, e os
    /// índices por expressão, que a comparação com um banco ignora.
    pub source: &'a Schema,
    pub diff: &'a SchemaDiff,
    pub dialect: SqlDialect,
    /// `true` quando `base` é o catálogo de um banco, sem os checks.
    pub catalog: bool,
    pub renames: &'a [Rename],
    /// Avisos pelo objeto alterado.
    pub destructive: Vec<(String, Warning)>,
    /// Nome do check de cada `(tabela, coluna)` de `base`, como está no banco.
    pub old_checks: &'a CheckNames,
    /// Nomes dos checks de enum de `head`: os que não seguem `naming::check_name`.
    pub head_checks: &'a CheckNames,
}

impl Input<'_> {
    pub(super) fn warnings(&self, target: &str, codes: &[WarningCode]) -> Vec<Warning> {
        self.destructive
            .iter()
            .filter(|(t, w)| t == target && codes.contains(&w.code))
            .map(|(_, w)| w.clone())
            .collect()
    }
}

pub(super) fn key(t: &Table) -> TableKey {
    (t.schema.clone(), t.name.clone())
}

/// Nome de cada check de `s`: o de enum em `enum_checks` ou o padrão.
pub(super) fn check_names(s: &Schema, enum_checks: &CheckNames) -> CheckNames {
    s.tables
        .iter()
        .flat_map(|t| {
            t.columns.iter().filter(|c| c.check.is_some()).map(|c| {
                (
                    (key(t), c.name.clone()),
                    column_check_name(enum_checks, t, &c.name),
                )
            })
        })
        .collect()
}

/// Passa as chaves de `names` para os nomes novos, sem mudar o nome da constraint.
pub(super) fn follow_renames(names: CheckNames, renames: &[Rename]) -> CheckNames {
    names
        .into_iter()
        .map(|(((schema, mut table), mut column), name)| {
            for r in renames {
                match r {
                    Rename::Table {
                        schema: s,
                        from,
                        to,
                    } if *s == schema && *from == table => table.clone_from(to),
                    Rename::Column {
                        schema: s,
                        table: t,
                        from,
                        to,
                    } if *s == schema && *t == table && *from == column => column.clone_from(to),
                    _ => {}
                }
            }
            (((schema, table), column), name)
        })
        .collect()
}

/// Etapas do script, na ordem em que rodam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    /// `ALTER TYPE ... ADD VALUE`: o valor novo não pode ser usado na transação que o cria.
    EnumValues,
    Schemas,
    /// MySQL e SQL Server recusam renomear uma coluna citada por um check.
    DropChecksEarly,
    Renames,
    Enums,
    DropFks,
    DropIndexes,
    DropChecks,
    DropPks,
    DropTables,
    CreateTables,
    AddColumns,
    AlterColumns,
    /// MySQL: a troca de PK é uma instrução só, depois que as colunas novas existem.
    SwapPks,
    DropColumns,
    AddPks,
    /// MySQL: `AUTO_INCREMENT` exige que a coluna já seja chave.
    AutoIncrement,
    CreateIndexes,
    AddChecks,
    AddFks,
    DropEnums,
}

struct Planner<'a> {
    input: &'a Input<'a>,
    d: SqlDialect,
    head_enums: EnumLookup<'a>,
    base_enums: EnumLookup<'a>,
    /// Enums do Postgres que perdem valores e por isso são recriados.
    recreated: HashSet<String>,
    stmts: Vec<(Phase, Stmt)>,
}

pub(super) fn plan(input: &Input<'_>) -> Vec<Stmt> {
    let mut p = Planner {
        input,
        d: input.dialect,
        head_enums: EnumLookup::new(input.head),
        base_enums: EnumLookup::new(input.base),
        recreated: HashSet::new(),
        stmts: Vec::new(),
    };
    p.schemas();
    p.renames();
    p.enums();
    p.tables();
    p.checks();
    p.refs();
    // `sort_by_key` é estável: dentro da etapa vale a ordem do diff.
    p.stmts.sort_by_key(|(phase, _)| *phase);
    p.stmts.into_iter().map(|(_, s)| s).collect()
}

/// Colunas de uma tabela existente cuja definição muda.
fn altered(m: &TableModified) -> impl Iterator<Item = (&Column, &Column)> {
    m.columns.iter().filter_map(|c| match c {
        Change::Modified { before, after } => Some((before, after)),
        _ => None,
    })
}

impl<'a> Planner<'a> {
    fn push(&mut self, phase: Phase, sql: impl AsRef<str>) {
        self.push_warned(phase, sql, Vec::new());
    }

    fn push_warned(&mut self, phase: Phase, sql: impl AsRef<str>, warnings: Vec<Warning>) {
        self.stmts.push((
            phase,
            Stmt {
                sql: sql.as_ref().trim_end().to_owned(),
                warnings,
                transactional: phase != Phase::EnumValues,
            },
        ));
    }

    fn ident(&self, name: &str) -> String {
        let mut out = String::new();
        write_single_ident(&mut out, name, self.d);
        out
    }

    fn table(&self, schema: Option<&str>, name: &str) -> String {
        let mut out = String::new();
        write_qualified_ident(&mut out, schema, name, self.d);
        out
    }

    fn string(&self, s: &str) -> String {
        let mut out = String::new();
        write_sql_string(&mut out, s, self.d);
        out
    }

    fn ty(&self, c: &Column) -> String {
        let mut out = String::new();
        write_column_type(&mut out, &c.ty, self.head_enums.get(&c.ty), self.d);
        out
    }

    fn schemas(&mut self) {
        let names = |s: &Schema| -> BTreeSet<String> {
            s.tables
                .iter()
                .filter_map(|t| t.schema.clone())
                .chain(s.enums.iter().filter_map(|e| e.schema.clone()))
                .collect()
        };
        let existing = names(self.input.base);
        for s in names(self.input.head).difference(&existing) {
            let mut sql = String::new();
            write_create_schema(&mut sql, s, self.d);
            if !sql.is_empty() {
                self.push(Phase::Schemas, sql);
            }
        }
    }

    fn renames(&mut self) {
        let blind = self.input.catalog && self.checks_block_renames();
        for r in self.input.renames {
            let warnings = match r {
                Rename::Column { table, from, .. } if blind => vec![Warning {
                    code: WarningCode::CheckBlocksRename,
                    target: format!("{table}.{from}"),
                }],
                _ => Vec::new(),
            };
            let sql = match r {
                Rename::Table { schema, from, to } => {
                    let old = self.table(schema.as_deref(), from);
                    if self.d == SqlDialect::SqlServer {
                        format!(
                            "EXEC sp_rename N{}, N{};",
                            self.string(&old),
                            self.string(to)
                        )
                    } else {
                        format!("ALTER TABLE {old} RENAME TO {};", self.ident(to))
                    }
                }
                Rename::Column {
                    schema,
                    table,
                    from,
                    to,
                } => {
                    let t = self.table(schema.as_deref(), table);
                    if self.d == SqlDialect::SqlServer {
                        format!(
                            "EXEC sp_rename N{}, N{}, 'COLUMN';",
                            self.string(&format!("{t}.{}", self.ident(from))),
                            self.string(to)
                        )
                    } else {
                        format!(
                            "ALTER TABLE {t} RENAME COLUMN {} TO {};",
                            self.ident(from),
                            self.ident(to)
                        )
                    }
                }
            };
            self.push_warned(Phase::Renames, sql, warnings);
        }
    }

    /// Só o Postgres tem enums à parte; nos outros a preparação já os levou para as colunas.
    fn enums(&mut self) {
        let diff = self.input.diff;
        for change in &diff.enums {
            match change {
                EnumChange::Added(e) => {
                    let mut sql = String::new();
                    write_create_enum(&mut sql, e, self.d);
                    self.push(Phase::Enums, sql);
                }
                EnumChange::Removed(e) => {
                    let name = self.table(e.schema.as_deref(), &e.name);
                    self.push(Phase::DropEnums, format!("DROP TYPE {name};"));
                }
                EnumChange::Modified(m) => self.modified_enum(m),
            }
        }
    }

    fn modified_enum(&mut self, m: &EnumModified) {
        let Some(head) = self
            .input
            .head
            .enums
            .iter()
            .find(|e| e.name == m.name && e.schema == m.schema)
        else {
            return;
        };
        let name = self.table(m.schema.as_deref(), &m.name);
        if m.values.iter().any(|v| matches!(v, Change::Removed(_))) {
            let qualified = head.qualified_name();
            let warnings: Vec<Warning> = head_removed(m)
                .flat_map(|v| {
                    self.input.warnings(
                        &format!("{qualified}.{v}"),
                        &[WarningCode::EnumValueRemoved],
                    )
                })
                .collect();
            let old = format!("{}{OLD_ENUM_SUFFIX}", m.name);
            let mut create = String::new();
            write_create_enum(&mut create, head, self.d);
            self.push(
                Phase::Enums,
                format!("ALTER TYPE {name} RENAME TO {};", self.ident(&old)),
            );
            self.push_warned(Phase::Enums, create, warnings);
            let old = self.table(m.schema.as_deref(), &old);
            self.push(Phase::DropEnums, format!("DROP TYPE {old};"));
            self.recreated.insert(m.name.clone());
            self.recreated.insert(qualified);
            return;
        }
        for (i, v) in head.values.iter().enumerate() {
            let is_new = m
                .values
                .iter()
                .any(|c| matches!(c, Change::Added(a) if a.name == v.name));
            if !is_new {
                continue;
            }
            // O valor anterior já existe: ou estava no banco, ou acabou de ser criado.
            let position = match (i.checked_sub(1).and_then(|p| head.values.get(p)), i) {
                (Some(prev), _) => format!(" AFTER {}", self.string(&prev.name)),
                (None, _) => first_existing(head, m)
                    .map(|next| format!(" BEFORE {}", self.string(next)))
                    .unwrap_or_default(),
            };
            let value = self.string(&v.name);
            self.push(
                Phase::EnumValues,
                format!("ALTER TYPE {name} ADD VALUE IF NOT EXISTS {value}{position};"),
            );
        }
    }

    fn tables(&mut self) {
        let input = self.input;
        let (ordered, _) = topological_order(input.head);
        for t in ordered {
            let added = input.diff.tables.iter().any(
                |c| matches!(c, TableChange::Added(a) if a.name == t.name && a.schema == t.schema),
            );
            if added {
                self.create_table(t);
            }
        }
        let (ordered, _) = topological_order(input.base);
        for t in ordered.into_iter().rev() {
            let removed = input.diff.tables.iter().any(
                |c| matches!(c, TableChange::Removed(r) if r.name == t.name && r.schema == t.schema),
            );
            if removed {
                let name = self.table(t.schema.as_deref(), &t.name);
                let warnings = input.warnings(&t.qualified_name(), &[WarningCode::TableDropped]);
                self.push_warned(Phase::DropTables, format!("DROP TABLE {name};"), warnings);
            }
        }
        for change in &input.diff.tables {
            if let TableChange::Modified(m) = change {
                self.modified_table(m);
            }
        }
        if !self.recreated.is_empty() {
            self.convert_recreated_enums();
        }
    }

    fn create_table(&mut self, t: &Table) {
        let mut sql = String::new();
        write_create_table(
            &mut sql,
            t,
            &self.head_enums,
            self.input.head_checks,
            &[],
            self.d,
        );
        self.push(Phase::CreateTables, sql);
        for ix in t.indexes.iter().filter(|ix| !ix.pk) {
            self.create_index(t, ix);
        }
    }

    fn create_index(&mut self, t: &Table, ix: &IndexDef) {
        let name = ix.name.clone().unwrap_or_default();
        let mut sql = String::new();
        // A FK do Oracle só aceita apontar para uma constraint, não para um índice único.
        if self.d == SqlDialect::Oracle && ix.unique && index_columns(ix).len() == ix.columns.len()
        {
            sql = format!(
                "ALTER TABLE {} ADD CONSTRAINT {} UNIQUE (",
                self.table(t.schema.as_deref(), &t.name),
                self.ident(&name)
            );
            write_index_cols(&mut sql, ix, self.d);
            sql.push_str(");");
        } else {
            write_create_index(&mut sql, t, ix, &name, self.d);
        }
        self.push(Phase::CreateIndexes, sql);
    }

    fn drop_index(&mut self, schema: Option<&str>, table: &str, ix: &IndexDef) {
        let t = self.table(schema, table);
        let raw = ix.name.clone().unwrap_or_default();
        let name = self.ident(&raw);
        let in_schema = self.table(schema, &raw);
        // Um único pode ter nascido como constraint ou como índice; cada forma tem o seu `DROP`.
        let sql = match self.d {
            SqlDialect::Postgres if ix.unique => format!(
                "ALTER TABLE {t} DROP CONSTRAINT IF EXISTS {name};\nDROP INDEX IF EXISTS {in_schema};"
            ),
            SqlDialect::SqlServer if ix.unique => format!(
                "ALTER TABLE {t} DROP CONSTRAINT IF EXISTS {name};\nDROP INDEX IF EXISTS {name} ON {t};"
            ),
            SqlDialect::Oracle if ix.unique => format!(
                "BEGIN\n  EXECUTE IMMEDIATE {};\nEXCEPTION WHEN OTHERS THEN\n  IF SQLCODE = -2443 THEN EXECUTE IMMEDIATE {}; ELSE RAISE; END IF;\nEND;\n/",
                self.string(&format!("ALTER TABLE {t} DROP CONSTRAINT {name}")),
                self.string(&format!("DROP INDEX {in_schema}"))
            ),
            SqlDialect::Postgres | SqlDialect::Oracle | SqlDialect::Sqlite => {
                format!("DROP INDEX {in_schema};")
            }
            SqlDialect::Mysql | SqlDialect::SqlServer => format!("DROP INDEX {name} ON {t};"),
        };
        self.push(Phase::DropIndexes, sql);
    }

    fn modified_table(&mut self, m: &TableModified) {
        let Some((base, head)) = self.both(m) else {
            return;
        };
        let t = self.table(m.schema.as_deref(), &m.name);

        // O SQL Server recusa alterar uma coluna que um índice ou a PK usa.
        let touched: HashSet<&str> = if self.d == SqlDialect::SqlServer {
            altered(m)
                .filter(|(b, a)| b.ty != a.ty || b.not_null != a.not_null)
                .map(|(_, a)| a.name.as_str())
                .collect()
        } else {
            HashSet::new()
        };
        let uses_altered = |ix: &IndexDef| index_columns(ix).iter().any(|c| touched.contains(c));

        let mut pk_before = None;
        let mut pk_after = None;
        for ix in &base.indexes {
            let kept = head.indexes.contains(ix);
            if kept && !uses_altered(ix) {
                continue;
            }
            if ix.pk {
                pk_before = Some(ix);
            } else {
                self.drop_index(m.schema.as_deref(), &m.name, ix);
            }
        }
        for ix in &head.indexes {
            let kept = base.indexes.contains(ix);
            if kept && !uses_altered(ix) {
                continue;
            }
            if ix.pk {
                pk_after = Some(ix);
            } else {
                self.create_index(head, ix);
            }
        }
        self.primary_key(base, head, pk_before, pk_after);

        for change in &m.columns {
            match change {
                Change::Added(c) => self.add_column(head, c),
                Change::Removed(c) => self.drop_column(head, c),
                Change::Modified { before, after } => {
                    if self.d == SqlDialect::Mysql {
                        self.modify_mysql(head, after);
                        if after.increment {
                            self.auto_increment(head, after);
                        }
                    } else {
                        self.alter_column(&t, &head.qualified_name(), before, after);
                    }
                }
            }
        }
    }

    fn both(&self, m: &TableModified) -> Option<(&'a Table, &'a Table)> {
        let find = |s: &'a Schema| {
            s.tables
                .iter()
                .find(|t| t.name == m.name && t.schema == m.schema)
        };
        Some((find(self.input.base)?, find(self.input.head)?))
    }

    fn primary_key(
        &mut self,
        base: &Table,
        head: &Table,
        before: Option<&IndexDef>,
        after: Option<&IndexDef>,
    ) {
        if before.is_none() && after.is_none() {
            return;
        }
        let t = self.table(head.schema.as_deref(), &head.name);
        let add = after.map(|ix| {
            let mut sql = String::from("ADD ");
            write_primary_key_name(&mut sql, Some(ix), self.d);
            sql.push_str("PRIMARY KEY (");
            write_index_cols(&mut sql, ix, self.d);
            sql.push(')');
            sql
        });

        if self.d == SqlDialect::Mysql {
            // Uma coluna `AUTO_INCREMENT` não pode ficar um instante sem chave.
            if let Some(old) = before {
                for c in &base.columns {
                    if c.increment && old.references_column(&c.name) {
                        let plain = Column {
                            increment: false,
                            ..c.clone()
                        };
                        let sql = self.mysql_modify_sql(head, &plain);
                        self.push(Phase::DropPks, sql);
                        if let Some(kept) = head.columns.iter().find(|h| h.name == c.name)
                            && kept.increment
                        {
                            self.auto_increment(head, kept);
                        }
                    }
                }
            }
            let parts: Vec<String> = before
                .map(|_| "DROP PRIMARY KEY".to_owned())
                .into_iter()
                .chain(add)
                .collect();
            self.push(
                Phase::SwapPks,
                format!("ALTER TABLE {t} {};", parts.join(", ")),
            );
            return;
        }
        if let Some(old) = before {
            let sql = self.drop_primary_key(&t, old.name.as_deref());
            self.push(Phase::DropPks, sql);
        }
        if let Some(add) = add {
            self.push(Phase::AddPks, format!("ALTER TABLE {t} {add};"));
        }
    }

    /// Sem nome declarado, a PK tem o nome que o banco escolheu: é preciso procurá-lo.
    fn drop_primary_key(&self, t: &str, name: Option<&str>) -> String {
        if self.d == SqlDialect::Oracle {
            return format!("ALTER TABLE {t} DROP PRIMARY KEY;");
        }
        if let Some(name) = name {
            return format!("ALTER TABLE {t} DROP CONSTRAINT {};", self.ident(name));
        }
        if self.d == SqlDialect::SqlServer {
            return self.tsql_drop_constraint(
                t,
                &format!(
                    "sys.key_constraints WHERE type = 'PK' AND parent_object_id = OBJECT_ID(N{})",
                    self.string(t)
                ),
            );
        }
        format!(
            "DO $migration$\nBEGIN\n  EXECUTE (SELECT format('ALTER TABLE %s DROP CONSTRAINT %I', conrelid::regclass, conname)\n    FROM pg_constraint WHERE contype = 'p' AND conrelid = {}::regclass);\nEND $migration$;",
            self.string(t)
        )
    }

    /// Derruba a constraint que `from_where` encontra no catálogo. Roda num `EXEC` próprio para que
    /// a variável não se repita no lote.
    fn tsql_drop_constraint(&self, t: &str, from_where: &str) -> String {
        let body = format!(
            "DECLARE @sql nvarchar(max); SELECT @sql = N{} + QUOTENAME(name) FROM {from_where}; IF @sql IS NOT NULL EXEC(@sql);",
            self.string(&format!("ALTER TABLE {t} DROP CONSTRAINT "))
        );
        format!("EXEC(N{});", self.string(&body))
    }

    fn drop_default_tsql(&self, t: &str, column: &str) -> String {
        self.tsql_drop_constraint(
            t,
            &format!(
                "sys.default_constraints WHERE parent_object_id = OBJECT_ID(N{table}) AND parent_column_id = COLUMNPROPERTY(OBJECT_ID(N{table}), N{column}, 'ColumnId')",
                table = self.string(t),
                column = self.string(column)
            ),
        )
    }

    /// `"col" TIPO [identity] [DEFAULT ...] [NOT NULL]`, sem check: ele vem depois, com nome.
    fn column_definition(&self, c: &Column) -> String {
        let mut out = format!("{} {}", self.ident(&c.name), self.ty(c));
        if self.d != SqlDialect::Mysql {
            write_identity(&mut out, c, self.d);
        }
        write_default_clause(&mut out, c, self.d);
        if c.not_null {
            out.push_str(" NOT NULL");
        }
        out
    }

    fn add_column(&mut self, head: &Table, c: &Column) {
        let t = self.table(head.schema.as_deref(), &head.name);
        let def = self.column_definition(c);
        let sql = match self.d {
            SqlDialect::SqlServer => format!("ALTER TABLE {t} ADD {def};"),
            SqlDialect::Oracle => format!("ALTER TABLE {t} ADD ({def});"),
            _ => format!(
                "ALTER TABLE {t} ADD COLUMN {def}{};",
                self.mysql_comment(head, &c.name)
            ),
        };
        let warnings = self.input.warnings(
            &format!("{}.{}", head.qualified_name(), c.name),
            &[WarningCode::NotNullWithoutDefault],
        );
        self.push_warned(Phase::AddColumns, sql, warnings);
        if self.d == SqlDialect::Mysql && c.increment {
            self.auto_increment(head, c);
        }
    }

    fn drop_column(&mut self, head: &Table, c: &Column) {
        let t = self.table(head.schema.as_deref(), &head.name);
        if self.d == SqlDialect::SqlServer && c.default_value.is_some() {
            let sql = self.drop_default_tsql(&t, &c.name);
            self.push(Phase::DropColumns, sql);
        }
        let warnings = self.input.warnings(
            &format!("{}.{}", head.qualified_name(), c.name),
            &[WarningCode::ColumnDropped],
        );
        let column = self.ident(&c.name);
        self.push_warned(
            Phase::DropColumns,
            format!("ALTER TABLE {t} DROP COLUMN {column};"),
            warnings,
        );
    }

    /// Nota da coluna: um `MODIFY` sem `COMMENT` apagaria a que está no banco.
    fn mysql_comment(&self, head: &Table, column: &str) -> String {
        if self.d != SqlDialect::Mysql {
            return String::new();
        }
        self.input
            .source
            .tables
            .iter()
            .find(|t| t.name == head.name && t.schema == head.schema)
            .and_then(|t| t.columns.iter().find(|c| c.name == column))
            .and_then(|c| c.note.as_deref())
            .map(|n| format!(" COMMENT {}", self.string(n)))
            .unwrap_or_default()
    }

    fn mysql_modify_sql(&self, head: &Table, c: &Column) -> String {
        let mut def = self.column_definition(c);
        write_identity(&mut def, c, self.d);
        format!(
            "ALTER TABLE {} MODIFY COLUMN {def}{};",
            self.table(head.schema.as_deref(), &head.name),
            self.mysql_comment(head, &c.name)
        )
    }

    fn modify_mysql(&mut self, head: &Table, after: &Column) {
        let plain = Column {
            increment: false,
            ..after.clone()
        };
        let sql = self.mysql_modify_sql(head, &plain);
        let warnings = self.input.warnings(
            &format!("{}.{}", head.qualified_name(), after.name),
            &[
                WarningCode::TypeNarrowed,
                WarningCode::NotNullWithoutDefault,
                WarningCode::EnumValueRemoved,
            ],
        );
        self.push_warned(Phase::AlterColumns, sql, warnings);
    }

    fn auto_increment(&mut self, head: &Table, c: &Column) {
        let sql = self.mysql_modify_sql(head, c);
        if !self.stmts.iter().any(|(_, s)| s.sql == sql) {
            self.push(Phase::AutoIncrement, sql);
        }
    }

    fn alter_column(&mut self, t: &str, table: &str, before: &Column, after: &Column) {
        let target = format!("{table}.{}", after.name);
        let type_warnings = self.input.warnings(&target, &[WarningCode::TypeNarrowed]);
        let null_warnings = self
            .input
            .warnings(&target, &[WarningCode::NotNullWithoutDefault]);
        match self.d {
            SqlDialect::Postgres => {
                self.alter_postgres(t, before, after, type_warnings, null_warnings);
            }
            SqlDialect::SqlServer => {
                let mut warnings = type_warnings;
                warnings.extend(null_warnings);
                self.alter_sqlserver(t, &target, before, after, warnings);
            }
            _ => {
                let mut warnings = type_warnings;
                warnings.extend(null_warnings);
                self.alter_oracle(t, &target, before, after, warnings);
            }
        }
    }

    fn alter_postgres(
        &mut self,
        t: &str,
        before: &Column,
        after: &Column,
        type_warnings: Vec<Warning>,
        null_warnings: Vec<Warning>,
    ) {
        let column = format!("ALTER TABLE {t} ALTER COLUMN {}", self.ident(&after.name));
        // Um enum recriado tem o mesmo nome, mas é outro tipo.
        let retyped = before.ty != after.ty || self.recreated.contains(&after.ty);
        let default_changed = before.default_value != after.default_value;
        // O default antigo pode não converter para o tipo novo.
        if before.default_value.is_some() && (retyped || default_changed) {
            self.push(Phase::AlterColumns, format!("{column} DROP DEFAULT;"));
        }
        if before.increment && !after.increment {
            // `serial` é um default; identity não é. Depois de uma, a outra não faz nada.
            self.push(
                Phase::AlterColumns,
                format!("{column} DROP IDENTITY IF EXISTS;\n{column} DROP DEFAULT;"),
            );
        }
        if retyped {
            let sql = format!(
                "{column} TYPE {}{};",
                self.ty(after),
                self.using(before, after)
            );
            self.push_warned(Phase::AlterColumns, sql, type_warnings);
        }
        if before.not_null != after.not_null {
            let verb = if after.not_null { "SET" } else { "DROP" };
            self.push_warned(
                Phase::AlterColumns,
                format!("{column} {verb} NOT NULL;"),
                null_warnings,
            );
        }
        if let Some(default) = &after.default_value
            && (retyped || default_changed)
        {
            let mut sql = format!("{column} SET DEFAULT ");
            write_default_literal(&mut sql, default, self.d);
            sql.push(';');
            self.push(Phase::AlterColumns, sql);
        }
        if after.increment && !before.increment {
            if !after.not_null {
                self.push(Phase::AlterColumns, format!("{column} SET NOT NULL;"));
            }
            self.push(
                Phase::AlterColumns,
                format!("{column} ADD GENERATED BY DEFAULT AS IDENTITY;"),
            );
            // A sequência nasce em 1: sem isto, o próximo INSERT repetiria um valor existente.
            let name = self.ident(&after.name);
            self.push(
                Phase::AlterColumns,
                format!(
                    "SELECT setval(pg_get_serial_sequence({}, {}), COALESCE(MAX({name}), 0) + 1, false) FROM {t};",
                    self.string(t),
                    self.string(&after.name)
                ),
            );
        }
    }

    /// ` USING ...` quando o Postgres não converte o tipo sozinho.
    fn using(&self, before: &Column, after: &Column) -> String {
        let column = self.ident(&after.name);
        let from_enum = self.base_enums.get(&before.ty).is_some();
        let to_enum = self.head_enums.get(&after.ty).is_some();
        if from_enum || to_enum {
            return format!(" USING {column}::text::{}", self.ty(after));
        }
        if pg_converts_alone(&before.ty, &after.ty) {
            String::new()
        } else {
            format!(" USING {column}::{}", self.ty(after))
        }
    }

    fn alter_sqlserver(
        &mut self,
        t: &str,
        target: &str,
        before: &Column,
        after: &Column,
        warnings: Vec<Warning>,
    ) {
        if before.increment != after.increment {
            self.unsupported(target);
        }
        let retyped = before.ty != after.ty;
        let reset_default = retyped || before.default_value != after.default_value;
        if before.default_value.is_some() && reset_default {
            let sql = self.drop_default_tsql(t, &after.name);
            self.push(Phase::AlterColumns, sql);
        }
        let column = self.ident(&after.name);
        if retyped || before.not_null != after.not_null {
            let null = if after.not_null { "NOT NULL" } else { "NULL" };
            self.push_warned(
                Phase::AlterColumns,
                format!(
                    "ALTER TABLE {t} ALTER COLUMN {column} {} {null};",
                    self.ty(after)
                ),
                warnings,
            );
        }
        if let Some(default) = &after.default_value
            && reset_default
        {
            let mut value = String::new();
            write_default_literal(&mut value, default, self.d);
            self.push(
                Phase::AlterColumns,
                format!("ALTER TABLE {t} ADD DEFAULT {value} FOR {column};"),
            );
        }
    }

    fn alter_oracle(
        &mut self,
        t: &str,
        target: &str,
        before: &Column,
        after: &Column,
        mut warnings: Vec<Warning>,
    ) {
        let column = self.ident(&after.name);
        if before.increment && !after.increment {
            self.push(
                Phase::AlterColumns,
                format!("ALTER TABLE {t} MODIFY ({column} DROP IDENTITY);"),
            );
        } else if after.increment && !before.increment {
            self.unsupported(target);
        }
        let mut def = column;
        if before.ty != after.ty {
            def.push(' ');
            let ty = self.ty(after);
            if !oracle_accepts_with_rows(&self.ty(before), &ty) {
                warnings.push(Warning {
                    code: WarningCode::NeedsEmptyColumn,
                    target: target.to_owned(),
                });
            }
            def.push_str(&ty);
        }
        if before.default_value != after.default_value {
            if after.default_value.is_some() {
                write_default_clause(&mut def, after, self.d);
            } else {
                def.push_str(" DEFAULT NULL");
            }
        }
        // O Oracle recusa repetir a nulidade que a coluna já tem.
        match (before.not_null, after.not_null) {
            (false, true) => def.push_str(" NOT NULL"),
            (true, false) => def.push_str(" NULL"),
            _ => {}
        }
        if def.len() > self.ident(&after.name).len() {
            self.push_warned(
                Phase::AlterColumns,
                format!("ALTER TABLE {t} MODIFY ({def});"),
                warnings,
            );
        }
    }

    fn unsupported(&mut self, target: &str) {
        let warning = Warning {
            code: WarningCode::Unsupported,
            target: target.to_owned(),
        };
        self.push_warned(
            Phase::AlterColumns,
            format!(
                "-- Not migrated: auto-increment of {}",
                super::one_line(target)
            ),
            vec![warning],
        );
    }

    /// Leva para o enum recriado as colunas que o usavam e não mudaram de tipo no diff.
    fn convert_recreated_enums(&mut self) {
        let input = self.input;
        for t in &input.head.tables {
            let Some(base) = input
                .base
                .tables
                .iter()
                .find(|b| b.name == t.name && b.schema == t.schema)
            else {
                continue;
            };
            let name = self.table(t.schema.as_deref(), &t.name);
            for c in &t.columns {
                if !self.recreated.contains(&c.ty) {
                    continue;
                }
                // As colunas que mudaram no diff já foram convertidas.
                let Some(before) = base.columns.iter().find(|b| *b == c) else {
                    continue;
                };
                let column = format!("ALTER TABLE {name} ALTER COLUMN {}", self.ident(&c.name));
                if before.default_value.is_some() {
                    self.push(Phase::AlterColumns, format!("{column} DROP DEFAULT;"));
                }
                let sql = format!("{column} TYPE {}{};", self.ty(c), self.using(before, c));
                self.push(Phase::AlterColumns, sql);
                if let Some(default) = &c.default_value {
                    let mut sql = format!("{column} SET DEFAULT ");
                    write_default_literal(&mut sql, default, self.d);
                    sql.push(';');
                    self.push(Phase::AlterColumns, sql);
                }
            }
        }
    }

    /// Compara os checks à parte do diff: uma renomeação muda o nome da constraint sem mudar a
    /// coluna, e o próximo `DROP` precisa achar o nome derivado do estado novo.
    fn checks(&mut self) {
        let input = self.input;
        for head in &input.head.tables {
            let Some(base) = input
                .base
                .tables
                .iter()
                .find(|b| b.name == head.name && b.schema == head.schema)
            else {
                continue;
            };
            let t = self.table(head.schema.as_deref(), &head.name);
            let mut columns: Vec<&Column> = base.columns.iter().collect();
            columns.extend(
                head.columns
                    .iter()
                    .filter(|h| !base.columns.iter().any(|b| b.name == h.name)),
            );
            for c in columns {
                let before = base
                    .columns
                    .iter()
                    .find(|b| b.name == c.name)
                    .and_then(|b| b.check.as_deref().map(|e| (b, e)));
                let after = head
                    .columns
                    .iter()
                    .find(|h| h.name == c.name)
                    .and_then(|h| h.check.as_deref());
                let new_name = column_check_name(input.head_checks, head, &c.name);
                let old_name = input
                    .old_checks
                    .get(&(key(base), c.name.clone()))
                    .unwrap_or(&new_name);
                let retyped = self.d == SqlDialect::SqlServer
                    && head.columns.iter().any(|h| {
                        h.name == c.name
                            && before.is_some_and(|(b, _)| b.ty != h.ty || b.not_null != h.not_null)
                    });
                let unchanged =
                    before.map(|(_, e)| e) == after && *old_name == new_name && !retyped;
                if unchanged {
                    continue;
                }
                if before.is_some() {
                    let warnings = input.warnings(
                        &format!("{}.{}", head.qualified_name(), c.name),
                        &[WarningCode::EnumValueRemoved],
                    );
                    let (phase, t) = if self.checks_block_renames() {
                        let old = self.name_before_renames(head);
                        (
                            Phase::DropChecksEarly,
                            self.table(head.schema.as_deref(), old),
                        )
                    } else {
                        (Phase::DropChecks, t.clone())
                    };
                    let sql = format!("ALTER TABLE {t} DROP CONSTRAINT {};", self.ident(old_name));
                    self.push_warned(phase, sql, warnings);
                }
                if let Some(expr) = after {
                    let sql = format!(
                        "ALTER TABLE {t} ADD CONSTRAINT {} CHECK ({expr});",
                        self.ident(&new_name)
                    );
                    self.push(Phase::AddChecks, sql);
                }
            }
        }
    }

    const fn checks_block_renames(&self) -> bool {
        matches!(self.d, SqlDialect::Mysql | SqlDialect::SqlServer)
    }

    fn name_before_renames<'t>(&self, t: &'t Table) -> &'t str
    where
        'a: 't,
    {
        self.input
            .renames
            .iter()
            .find_map(|r| match r {
                Rename::Table { schema, from, to } if *schema == t.schema && *to == t.name => {
                    Some(from.as_str())
                }
                _ => None,
            })
            .unwrap_or(&t.name)
    }

    fn refs(&mut self) {
        let input = self.input;
        for r in &input.base.refs {
            let kept = input.head.refs.iter().any(|h| h == r);
            if kept && !self.must_recreate(r) {
                continue;
            }
            let sql = self.drop_ref(r);
            self.push(Phase::DropFks, sql);
        }
        for r in &input.head.refs {
            let kept = input.base.refs.iter().any(|b| b == r);
            if kept && !self.must_recreate(r) {
                continue;
            }
            let mut sql = String::new();
            write_alter_fk(&mut sql, r, self.d);
            self.push(Phase::AddFks, sql);
        }
    }

    fn drop_ref(&self, r: &Ref) -> String {
        let t = self.table(r.from.schema.as_deref(), &r.from.table);
        let verb = if self.d == SqlDialect::Mysql {
            "DROP FOREIGN KEY"
        } else {
            "DROP CONSTRAINT"
        };
        format!(
            "ALTER TABLE {t} {verb} {};",
            self.ident(&naming::foreign_key_name(r))
        )
    }

    /// Uma FK que não muda ainda trava o que ela usa: o tipo das colunas dos dois lados, a chave
    /// do pai e, no MySQL, o índice das colunas do filho.
    fn must_recreate(&self, r: &Ref) -> bool {
        let retyped = |e: &schema::Endpoint| {
            self.modified(e.schema.as_deref(), &e.table)
                .is_some_and(|m| {
                    altered(m).any(|(b, a)| {
                        // O SQL Server também recusa mudar a nulidade de uma coluna de FK.
                        let altered = b.ty != a.ty
                            || (self.d == SqlDialect::SqlServer && b.not_null != a.not_null);
                        altered && e.cols().contains(&a.name.as_str())
                    })
                })
        };
        let mut parent_cols = r.to.cols();
        parent_cols.sort_unstable();
        let parent_key = self
            .modified(r.to.schema.as_deref(), &r.to.table)
            .is_some_and(|m| {
                dropped_indexes(m).any(|ix| {
                    let mut cols = index_columns(ix);
                    cols.sort_unstable();
                    (ix.pk || ix.unique) && cols == parent_cols
                })
            });
        let child_index = self.d == SqlDialect::Mysql
            && self
                .modified(r.from.schema.as_deref(), &r.from.table)
                .is_some_and(|m| {
                    dropped_indexes(m).any(|ix| index_columns(ix).starts_with(&r.from.cols()))
                });
        retyped(&r.from) || retyped(&r.to) || parent_key || child_index
    }

    fn modified(&self, schema: Option<&str>, name: &str) -> Option<&TableModified> {
        self.input.diff.tables.iter().find_map(|t| match t {
            TableChange::Modified(m) if m.schema.as_deref() == schema && m.name == name => Some(m),
            _ => None,
        })
    }
}

fn dropped_indexes(m: &TableModified) -> impl Iterator<Item = &IndexDef> {
    m.indexes.iter().filter_map(|c| match c {
        Change::Removed(ix) | Change::Modified { before: ix, .. } => Some(ix),
        Change::Added(_) => None,
    })
}

fn head_removed(m: &EnumModified) -> impl Iterator<Item = &str> {
    m.values.iter().filter_map(|v| match v {
        Change::Removed(v) => Some(v.name.as_str()),
        _ => None,
    })
}

/// Primeiro valor de `head` que o enum já tinha.
fn first_existing<'a>(head: &'a EnumDef, m: &EnumModified) -> Option<&'a str> {
    head.values.iter().map(|v| v.name.as_str()).find(|name| {
        !m.values
            .iter()
            .any(|c| matches!(c, Change::Added(a) if a.name == *name))
    })
}

/// Famílias entre as quais o `ALTER COLUMN ... TYPE` do Postgres converte sem `USING`.
fn pg_converts_alone(before: &str, after: &str) -> bool {
    #[derive(PartialEq)]
    enum Kind {
        Number,
        Text,
        Moment,
        Other,
    }
    let base = |ty: &str| {
        ty.split('(')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    };
    let kind = |b: &str| match b {
        "int" | "integer" | "int2" | "int4" | "int8" | "bigint" | "smallint" | "decimal"
        | "numeric" | "real" | "float" | "float4" | "float8" | "double" | "double precision" => {
            Kind::Number
        }
        "varchar" | "char" | "text" | "character varying" | "character" | "bpchar" => Kind::Text,
        "timestamp" | "datetime" | "timestamptz" | "date" => Kind::Moment,
        _ => Kind::Other,
    };
    let (b, a) = (base(before), base(after));
    match (kind(&b), kind(&a)) {
        (_, Kind::Text) => true,
        (Kind::Other, _) | (_, Kind::Other) => b == a,
        (b, a) => b == a,
    }
}

/// `true` quando o Oracle troca `from` por `to` numa coluna com linhas: mesma família e, nos
/// números, sem perder dígitos inteiros nem casas decimais (senão, ORA-01439 ou ORA-01440).
fn oracle_accepts_with_rows(from: &str, to: &str) -> bool {
    let (from_name, from_args) = type_parts(from);
    let (to_name, to_args) = type_parts(to);
    if from_name != to_name {
        return false;
    }
    if from_name != "NUMBER" {
        // Texto menor só falha se houver valor que não caiba, e isso já tem o próprio aviso.
        return true;
    }
    let (Some((from_precision, from_scale)), Some((to_precision, to_scale))) =
        (number_size(&from_args), number_size(&to_args))
    else {
        // Sem precisão, o destino comporta qualquer número.
        return to_args.is_empty();
    };
    to_scale >= from_scale && to_precision - to_scale >= from_precision - from_scale
}

/// Nome em maiúsculas, com os sinônimos de `NUMBER` unificados, e os argumentos de um tipo.
fn type_parts(ty: &str) -> (String, Vec<i32>) {
    let (name, args) = ty.split_once('(').unwrap_or((ty, ""));
    let name = name.trim().to_ascii_uppercase();
    let args = args
        .trim_end_matches(')')
        .split(',')
        .filter_map(|a| a.trim().parse().ok())
        .collect();
    let name = match name.as_str() {
        "DECIMAL" | "NUMERIC" => "NUMBER".to_owned(),
        _ => name,
    };
    (name, args)
}

/// Precisão e escala de um número.
fn number_size(args: &[i32]) -> Option<(i32, i32)> {
    args.first()
        .map(|p| (*p, args.get(1).copied().unwrap_or_default()))
}
