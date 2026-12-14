//! Traz para o texto as mudanças de um [`SchemaDiff`]: é o "Trazer para o modelo" do drift.
//!
//! Cada mudança vira as mesmas edições mínimas que a UI já faz, então comentários e formatação do
//! resto do arquivo ficam intactos. O diff vem da projeção física (`schema::physical`): PK e
//! `[unique]` chegam como índices e voltam a ser settings da coluna quando cabem nela.

use std::ops::Range;

use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as sig, parse, unquote};
use schema::{
    Change, Column, Endpoint, EnumChange, IndexColumn, IndexDef, Ref, Schema, SchemaDiff, Table,
    TableChange, TableModified, naming,
};

use crate::enums::{add_enum_value, delete_enum_value, enum_values, format_ident};
use crate::indexes::{add_index, delete_index, set_column_check, set_column_default};
use crate::model::{
    append_block, apply, delete_inherited_column, delete_table, find_column, find_effective_column,
    find_table, line_of, set_column_flag, set_column_type, table_qualified_name,
};

const PK: &str = "pk";
const NOT_NULL: &str = "not null";
const UNIQUE: &str = "unique";
const INCREMENT: &str = "increment";
/// Schemas que um banco assume quando o nome vem sem qualificador: o diff os omite.
const DEFAULT_SCHEMAS: [&str; 2] = ["public", "dbo"];
/// Início do tipo de uma coluna enum do `MySQL`, que guarda os valores na própria coluna.
const INLINE_ENUM: &str = "enum(";

/// Aplica `diff` a `text`, cujo schema atual é `model`.
pub(crate) fn apply_diff(text: &str, model: &Schema, diff: &SchemaDiff) -> String {
    let mut doc = Doc {
        text: text.to_owned(),
        model,
        diff,
    };
    // Primeiro o que sai, do mais preso ao mais solto; depois o que entra, na ordem inversa.
    for r in &diff.refs {
        if let Change::Removed(r) | Change::Modified { before: r, .. } = r {
            doc.remove_ref(r);
        }
    }
    for t in &diff.tables {
        if let TableChange::Removed(t) = t {
            let name = doc.address(SyntaxKind::Table, t.schema.as_deref(), &t.name);
            doc.edit(|text| Some(delete_table(text, &name?)));
        }
    }
    for e in &diff.enums {
        match e {
            EnumChange::Added(e) => {
                let values: Vec<String> = e.values.iter().map(|v| v.name.clone()).collect();
                doc.text = append_block(&doc.text, &enum_block(&e.qualified_name(), &values));
            }
            EnumChange::Removed(e) => {
                let name = doc.address(SyntaxKind::Enum, e.schema.as_deref(), &e.name);
                doc.edit(|text| Some(crate::enums::delete_enum(text, &name?)));
            }
            EnumChange::Modified(m) => {
                let Some(name) = doc.address(SyntaxKind::Enum, m.schema.as_deref(), &m.name) else {
                    continue;
                };
                for v in &m.values {
                    doc.edit(|text| match v {
                        Change::Added(v) => add_enum_value(text, &name, &v.name),
                        Change::Removed(v) => delete_enum_value(text, &name, &v.name),
                        Change::Modified { .. } => None,
                    });
                }
            }
        }
    }
    for t in &diff.tables {
        match t {
            TableChange::Added(t) => {
                let mut t = t.clone();
                for c in &mut t.columns {
                    c.ty = doc.declared_type(&t.name, c, None);
                }
                doc.text = append_block(&doc.text, &table_block(&t));
            }
            TableChange::Modified(m) => doc.modify_table(m),
            TableChange::Removed(_) => {}
        }
    }
    for r in &diff.refs {
        if let Change::Added(r) | Change::Modified { after: r, .. } = r {
            doc.add_ref(r);
        }
    }
    doc.text
}

struct Doc<'a> {
    text: String,
    model: &'a Schema,
    diff: &'a SchemaDiff,
}

impl Doc<'_> {
    /// Aplica uma edição; as que não se aplicam (`None`) deixam o texto como está.
    fn edit(&mut self, f: impl FnOnce(&str) -> Option<String>) {
        if let Some(text) = f(&self.text) {
            self.text = text;
        }
    }

    /// Nome com que a tabela ou o enum aparece no texto. O schema padrão pode estar escrito num
    /// lado e omitido no outro; qualquer outro schema é outro objeto.
    fn address(&self, kind: SyntaxKind, schema: Option<&str>, name: &str) -> Option<String> {
        let written: Vec<String> = parse(&self.text)
            .syntax()
            .children()
            .filter(|n| n.kind() == kind)
            .filter_map(|n| table_qualified_name(&n))
            .collect();
        let mut candidates = vec![qualified(schema, name)];
        match schema {
            None => candidates.extend(DEFAULT_SCHEMAS.map(|s| qualified(Some(s), name))),
            Some(s) if DEFAULT_SCHEMAS.contains(&s) => candidates.push(name.to_owned()),
            Some(_) => {}
        }
        candidates.into_iter().find(|c| written.contains(c))
    }

    /// O tipo de `c` como o DBML o escreve. Um `ENUM('a', 'b')` do banco vira um bloco `Enum`: o
    /// que a coluna já usa (`current`), outro com os mesmos valores ou um novo.
    fn declared_type(&mut self, table: &str, c: &Column, current: Option<&str>) -> String {
        let Some(values) = inline_enum_values(&c.ty) else {
            return c.ty.clone();
        };
        let enums = enum_values(&parse(&self.text).syntax());
        let used = enums
            .iter()
            .find(|(name, _)| current == Some(name.as_str()))
            .map(|(name, old)| (name.clone(), old.clone()));
        if let Some((name, old)) = used
            && (old == values || !self.shared_enum(&name, &c.ty))
        {
            if old != values {
                self.set_enum_values(&name, &old, &values);
            }
            return name;
        }
        if let Some((name, _)) = enums.iter().find(|(_, v)| *v == values) {
            return type_ident(name);
        }
        let base = format!("{table}_{}", c.name);
        let name = std::iter::once(base.clone())
            .chain((2..=enums.len() + 2).map(|n| format!("{base}_{n}")))
            .find(|n| !enums.iter().any(|(e, _)| e == n))
            .unwrap_or(base);
        self.text = append_block(&self.text, &enum_block(&name, &values));
        type_ident(&name)
    }

    /// `true` se o enum também é usado por uma coluna que não passa a ter o tipo `ty`.
    fn shared_enum(&self, name: &str, ty: &str) -> bool {
        self.model.tables.iter().any(|t| {
            t.columns.iter().filter(|c| c.ty == name).any(|c| {
                !self.diff.tables.iter().any(|change| {
                    matches!(change, TableChange::Modified(m) if m.name == t.name
                    && m.columns.iter().any(|change| {
                        matches!(change, Change::Modified { before, after }
                            if before.name == c.name && after.ty == ty)
                    }))
                })
            })
        })
    }

    /// Troca os valores de um enum mexendo só nos que mudaram; se a ordem não bater, que no `MySQL`
    /// faz parte do tipo, reescreve o bloco.
    fn set_enum_values(&mut self, name: &str, old: &[String], new: &[String]) {
        for v in old.iter().filter(|v| !new.contains(v)) {
            self.edit(|text| delete_enum_value(text, name, v));
        }
        for v in new.iter().filter(|v| !old.contains(v)) {
            self.edit(|text| add_enum_value(text, name, v));
        }
        let written = enum_values(&parse(&self.text).syntax());
        if !written.iter().any(|(n, v)| n == name && v == new) {
            self.edit(|text| {
                Some(append_block(
                    &crate::enums::delete_enum(text, name),
                    &enum_block(name, new),
                ))
            });
        }
    }

    fn modify_table(&mut self, m: &TableModified) {
        let Some(table) = self.address(SyntaxKind::Table, m.schema.as_deref(), &m.name) else {
            return;
        };
        let before = self
            .model
            .tables
            .iter()
            .find(|t| t.qualified_name() == table);
        self.remove_indexes(&table, before, m);
        // Tirar uma coluna herdada expande o partial: precisa vir antes de mexer nas outras.
        for c in &m.columns {
            if let Change::Removed(c) = c {
                self.edit(|text| delete_inherited_column(text, &table, &c.name, false));
            }
        }
        for c in &m.columns {
            match c {
                Change::Added(c) => {
                    let c = Column {
                        ty: self.declared_type(&m.name, c, None),
                        ..c.clone()
                    };
                    let line = column_line(&c, false, false, None);
                    self.edit(|text| {
                        crate::command::insert_columns(text, &table, &[line])
                            .ok()
                            .map(|p| p.apply(text))
                    });
                }
                Change::Removed(_) => {}
                Change::Modified { before: b, after } => {
                    self.own_column(&table, before, &b.name);
                    let mut after = after.clone();
                    if b.ty != after.ty {
                        let current = before
                            .and_then(|t| t.columns.iter().find(|c| c.name == b.name))
                            .map(|c| c.ty.as_str());
                        after.ty = self.declared_type(&m.name, &after, current);
                    }
                    let after = &after;
                    self.modify_column(&table, b, after, m);
                    // Onde o enum vira um check, o check do banco substitui o enum inteiro.
                    let is_enum = before
                        .and_then(|t| t.columns.iter().find(|c| c.name == b.name))
                        .is_some_and(|c| {
                            self.model.enums.iter().any(|e| {
                                c.ty == e.name || c.ty == qualified(e.schema.as_deref(), &e.name)
                            })
                        });
                    if is_enum && b.check != after.check {
                        self.edit(|text| set_column_type(text, &table, &after.name, &after.ty));
                    }
                }
            }
        }
        for ix in &m.indexes {
            let (Change::Added(ix) | Change::Modified { after: ix, .. }) = ix else {
                continue;
            };
            match column_setting(&m.name, ix) {
                Some((col, flag)) => {
                    self.own_column(&table, before, col);
                    self.edit(|text| set_column_flag(text, &table, col, flag, true));
                }
                None => self.edit(|text| add_index(text, &table, ix)),
            }
        }
    }

    fn modify_column(&mut self, table: &str, before: &Column, after: &Column, m: &TableModified) {
        let col = after.name.as_str();
        if before.ty != after.ty {
            self.edit(|text| set_column_type(text, table, col, &after.ty));
        }
        let joins_pk = m.indexes.iter().any(|ix| {
            matches!(ix, Change::Added(ix) | Change::Modified { after: ix, .. }
                if ix.pk && ix.references_column(col))
        });
        // Entrar na PK já implica `not null`.
        if before.not_null != after.not_null && !(after.not_null && joins_pk) {
            self.edit(|text| set_column_flag(text, table, col, NOT_NULL, after.not_null));
        }
        if before.increment != after.increment {
            self.edit(|text| set_column_flag(text, table, col, INCREMENT, after.increment));
        }
        if before.default_value != after.default_value {
            self.edit(|text| set_column_default(text, table, col, after.default_value.as_deref()));
        }
        if before.check != after.check {
            self.edit(|text| set_column_check(text, table, col, after.check.as_deref()));
        }
    }

    /// Uma coluna herdada de partial ganha uma versão própria na tabela antes de mudar: mexer no
    /// partial mudaria as outras tabelas que o usam.
    fn own_column(&mut self, table: &str, before: Option<&Table>, col: &str) {
        let root = parse(&self.text).syntax();
        let inherited = find_table(&root, table).is_some_and(|t| {
            find_column(&t, col).is_none() && find_effective_column(&root, &t, col).is_some()
        });
        let column = before.and_then(|t| t.columns.iter().find(|c| c.name == col));
        if let (true, Some(c)) = (inherited, column) {
            let line = column_line(c, c.pk, c.unique, c.note.as_deref());
            self.edit(|text| {
                crate::command::insert_columns(text, table, &[line])
                    .ok()
                    .map(|p| p.apply(text))
            });
        }
    }

    /// Tira os índices que somem ou mudam. As entradas do bloco saem da última para a primeira,
    /// para que as posições das outras continuem valendo.
    fn remove_indexes(&mut self, table: &str, before: Option<&Table>, m: &TableModified) {
        let Some(before) = before else { return };
        let mut positions = Vec::new();
        for ix in &m.indexes {
            let (Change::Removed(ix) | Change::Modified { before: ix, .. }) = ix else {
                continue;
            };
            let names = naming::index_names(before);
            let found = before
                .indexes
                .iter()
                .zip(&names)
                .enumerate()
                .filter(|(_, (b, _))| {
                    b.pk == ix.pk && b.unique == ix.unique && b.columns == ix.columns
                })
                // Dois índices iguais só se distinguem pelo nome.
                .max_by_key(|(_, (_, name))| ix.name.as_ref() == Some(name))
                .map(|(i, _)| i);
            if let Some(i) = found {
                positions.push(i);
            }
            for c in &before.columns {
                let in_index = ix.references_column(&c.name);
                let flag = if ix.pk && c.pk && in_index {
                    PK
                } else if ix.unique && c.unique && in_index && ix.columns.len() == 1 {
                    UNIQUE
                } else {
                    continue;
                };
                self.own_column(table, Some(before), &c.name);
                self.edit(|text| set_column_flag(text, table, &c.name, flag, false));
            }
            if ix.pk {
                self.keep_not_null(table, before, ix, m);
            }
        }
        positions.sort_unstable();
        positions.dedup();
        for i in positions.into_iter().rev() {
            self.edit(|text| delete_index(text, table, i));
        }
    }

    /// Quem sai da PK deixa de ser `not null` por implicação: escreve o que o banco ainda exige.
    fn keep_not_null(&mut self, table: &str, before: &Table, pk: &IndexDef, m: &TableModified) {
        for c in before
            .columns
            .iter()
            .filter(|c| !c.not_null && pk.references_column(&c.name))
        {
            let still_in_pk = m.indexes.iter().any(|ix| {
                matches!(ix, Change::Added(ix) | Change::Modified { after: ix, .. }
                    if ix.pk && ix.references_column(&c.name))
            });
            let dropped = m.columns.iter().any(|change| match change {
                Change::Removed(r) => r.name == c.name,
                Change::Modified { after, .. } => after.name == c.name && !after.not_null,
                Change::Added(_) => false,
            });
            if !still_in_pk && !dropped {
                self.own_column(table, Some(before), &c.name);
                self.edit(|text| set_column_flag(text, table, &c.name, NOT_NULL, true));
            }
        }
    }

    /// Remove a relação, na linha `Ref` ou no `[ref: ...]` da coluna, e deixa as colunas.
    fn remove_ref(&mut self, r: &Ref) {
        let root = parse(&self.text).syntax();
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for node in root.children() {
            match node.kind() {
                SyntaxKind::Ref => {
                    if self.ref_matches(&ref_body(&node), None, r) {
                        edits.push((line_of(&self.text, node_range(&node)), String::new()));
                    }
                }
                SyntaxKind::Table => {
                    let Some(table) = table_qualified_name(&node) else {
                        continue;
                    };
                    for c in node.children().filter(|n| n.kind() == SyntaxKind::Column) {
                        edits.extend(self.inline_ref_edit(&table, &c, r));
                    }
                }
                _ => {}
            }
        }
        self.text = apply(&self.text, edits);
    }

    /// Tira de `[...]` a parte `ref:` que corresponde a `r`.
    fn inline_ref_edit(
        &self,
        table: &str,
        column: &SyntaxNode,
        r: &Ref,
    ) -> Option<(Range<usize>, String)> {
        let toks = sig(column);
        let name = unquote(toks.first()?.text()).to_owned();
        let open = toks.iter().position(|k| k.kind() == SyntaxKind::LBracket)?;
        let close = toks.iter().position(|k| k.kind() == SyntaxKind::RBracket)?;
        let inner = toks.get(open + 1..close)?;
        let mut kept = Vec::new();
        let mut removed = false;
        for part in inner.split(|k| k.kind() == SyntaxKind::Comma) {
            let (Some(first), Some(last)) = (part.first(), part.last()) else {
                continue;
            };
            let is_ref = first.text().eq_ignore_ascii_case("ref")
                && part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon);
            if is_ref && self.ref_matches(part.get(2..)?, Some((table, vec![name.clone()])), r) {
                removed = true;
                continue;
            }
            kept.push(self.text[start(first)..end(last)].to_owned());
        }
        if !removed {
            return None;
        }
        let whole = start(toks.get(open)?)..end(toks.get(close)?);
        Some(if kept.is_empty() {
            (
                self.text[..whole.start].trim_end().len()..whole.end,
                String::new(),
            )
        } else {
            (whole, format!("[{}]", kept.join(", ")))
        })
    }

    /// `true` se os tokens ligam as mesmas colunas que `r`, em qualquer sentido. Numa ref inline,
    /// `owner` é a ponta que a coluna representa.
    fn ref_matches(
        &self,
        toks: &[SyntaxToken],
        owner: Option<(&str, Vec<String>)>,
        r: &Ref,
    ) -> bool {
        let (left, rest) = match owner {
            Some((table, cols)) => ((table.to_owned(), cols), toks),
            None => match endpoint(toks) {
                Some((ep, used)) => (ep, &toks[used..]),
                None => return false,
            },
        };
        let op = rest
            .iter()
            .take_while(|t| matches!(t.text(), "<" | ">" | "-" | "<>"))
            .count();
        let Some((right, _)) = rest.get(op..).and_then(endpoint) else {
            return false;
        };
        let is = |(table, cols): &(String, Vec<String>), ep: &Endpoint| {
            self.same_table(table, &ep.qualified_table()) && *cols == ep.cols()
        };
        op > 0
            && ((is(&left, &r.from) && is(&right, &r.to))
                || (is(&left, &r.to) && is(&right, &r.from)))
    }

    /// `written` é como a tabela aparece no texto: pode ser um alias ou trazer o schema padrão.
    fn same_table(&self, written: &str, name: &str) -> bool {
        let resolved = self
            .model
            .tables
            .iter()
            .find(|t| t.alias.as_deref() == Some(written))
            .map_or_else(|| written.to_owned(), Table::qualified_name);
        without_default_schema(&resolved) == without_default_schema(name)
    }

    /// Acrescenta a relação, se as duas pontas existirem no texto.
    fn add_ref(&mut self, r: &Ref) {
        let root = parse(&self.text).syntax();
        let exists = |ep: &Endpoint| {
            let name = self.address(SyntaxKind::Table, ep.schema.as_deref(), &ep.table)?;
            let table = find_table(&root, &name)?;
            ep.cols()
                .iter()
                .all(|c| find_effective_column(&root, &table, c).is_some())
                .then(|| Endpoint {
                    schema: name
                        .strip_suffix(&format!(".{}", ep.table))
                        .map(str::to_owned),
                    ..ep.clone()
                })
        };
        let (Some(from), Some(to)) = (exists(&r.from), exists(&r.to)) else {
            return;
        };
        let line = ref_line(&Ref {
            from,
            to,
            ..r.clone()
        });
        let last_is_ref = self
            .text
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .is_some_and(|l| l.trim_start().to_ascii_lowercase().starts_with("ref"));
        if last_is_ref {
            self.text.truncate(self.text.trim_end().len());
            self.text.push('\n');
            self.text.push_str(&line);
        } else {
            self.text = append_block(&self.text, &line);
        }
    }
}

/// `schema.nome`, como as outras edições endereçam uma tabela ou um enum.
fn qualified(schema: Option<&str>, name: &str) -> String {
    schema.map_or_else(|| name.to_owned(), |s| format!("{s}.{name}"))
}

fn start(t: &SyntaxToken) -> usize {
    usize::from(t.text_range().start())
}

fn end(t: &SyntaxToken) -> usize {
    usize::from(t.text_range().end())
}

fn node_range(n: &SyntaxNode) -> Range<usize> {
    usize::from(n.text_range().start())..usize::from(n.text_range().end())
}

/// Tokens da relação num nó `Ref`, sem a palavra-chave e o nome.
fn ref_body(node: &SyntaxNode) -> Vec<SyntaxToken> {
    let toks = sig(node);
    let from = toks
        .iter()
        .position(|t| matches!(t.kind(), SyntaxKind::Colon | SyntaxKind::LBrace))
        .map_or(toks.len(), |i| i + 1);
    toks.into_iter()
        .skip(from)
        .filter(|t| t.kind() != SyntaxKind::Newline)
        .collect()
}

/// Lê `[schema.]tabela.coluna` ou `[schema.]tabela.(a, b)` no início de `toks`, com quantos tokens
/// usou.
fn endpoint(toks: &[SyntaxToken]) -> Option<((String, Vec<String>), usize)> {
    let word = |i: usize| {
        toks.get(i)
            .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
            .map(|t| unquote(t.text()).to_owned())
    };
    let text = |i: usize| toks.get(i).map(SyntaxToken::text);
    let mut path = vec![word(0)?];
    let mut i = 1;
    while text(i) == Some(".") {
        if text(i + 1) == Some("(") {
            let mut cols = Vec::new();
            i += 2;
            while text(i)? != ")" {
                cols.extend(word(i));
                i += 1;
            }
            return Some(((path.join("."), cols), i + 1));
        }
        path.push(word(i + 1)?);
        i += 2;
    }
    let column = path.pop()?;
    (!path.is_empty()).then(|| ((path.join("."), vec![column]), i))
}

fn without_default_schema(name: &str) -> &str {
    DEFAULT_SCHEMAS
        .iter()
        .find_map(|s| name.strip_prefix(s)?.strip_prefix('.'))
        .unwrap_or(name)
}

/// Valores de um `ENUM('a', 'it''s')` como a exportação do `MySQL` o escreve.
fn inline_enum_values(ty: &str) -> Option<Vec<String>> {
    let head = ty.get(..INLINE_ENUM.len())?;
    if !head.eq_ignore_ascii_case(INLINE_ENUM) {
        return None;
    }
    let mut values = Vec::new();
    let mut value: Option<String> = None;
    let mut chars = ty.get(INLINE_ENUM.len()..)?.chars().peekable();
    while let Some(ch) = chars.next() {
        match (&mut value, ch) {
            (Some(v), '\\') => v.extend(chars.next()),
            (Some(v), '\'') if chars.peek() == Some(&'\'') => v.extend(chars.next()),
            (Some(_), '\'') => values.extend(value.take()),
            (Some(v), _) => v.push(ch),
            (None, '\'') => value = Some(String::new()),
            (None, _) => {}
        }
    }
    (!values.is_empty()).then_some(values)
}

/// `schema.nome` com aspas onde o DBML exige.
fn type_ident(name: &str) -> String {
    name.split('.')
        .map(format_ident)
        .collect::<Vec<_>>()
        .join(".")
}

/// A coluna e o setting que bastam para escrever `ix`: PK de uma coluna ou único com o nome padrão.
fn column_setting<'a>(table: &str, ix: &'a IndexDef) -> Option<(&'a str, &'static str)> {
    let [IndexColumn::Column(col)] = ix.columns.as_slice() else {
        return None;
    };
    let default_name = ix
        .name
        .as_ref()
        .is_none_or(|n| *n == naming::unique_name(table, col));
    if ix.pk {
        Some((col, PK))
    } else if ix.unique && ix.index_type.is_none() && default_name {
        Some((col, UNIQUE))
    } else {
        None
    }
}

fn qualified_ident(schema: Option<&str>, name: &str) -> String {
    match schema {
        Some(s) => format!("{}.{}", format_ident(s), format_ident(name)),
        None => format_ident(name),
    }
}

fn column_line(c: &Column, pk: bool, unique: bool, note: Option<&str>) -> String {
    let mut settings = Vec::new();
    for (on, flag) in [
        (pk, PK),
        (c.increment, INCREMENT),
        (c.not_null && !pk, NOT_NULL),
        (unique, UNIQUE),
    ] {
        if on {
            settings.push(flag.to_owned());
        }
    }
    if let Some(d) = &c.default_value {
        settings.push(format!("default: {d}"));
    }
    if let Some(check) = &c.check {
        settings.push(format!("check: `{check}`"));
    }
    if let Some(note) = note {
        settings.push(format!("note: {}", crate::table::note_literal(note)));
    }
    let mut line = format!("{} {}", format_ident(&c.name), c.ty);
    if !settings.is_empty() {
        line.push_str(" [");
        line.push_str(&settings.join(", "));
        line.push(']');
    }
    line
}

fn table_block(t: &Table) -> String {
    let has = |col: &str, flag: &str| {
        t.indexes
            .iter()
            .any(|ix| column_setting(&t.name, ix) == Some((col, flag)))
    };
    let mut out = format!(
        "Table {} {{\n",
        qualified_ident(t.schema.as_deref(), &t.name)
    );
    for c in &t.columns {
        out.push_str("  ");
        out.push_str(&column_line(
            c,
            has(&c.name, PK),
            has(&c.name, UNIQUE),
            None,
        ));
        out.push('\n');
    }
    let rest: Vec<&IndexDef> = t
        .indexes
        .iter()
        .filter(|ix| column_setting(&t.name, ix).is_none())
        .collect();
    if !rest.is_empty() {
        out.push_str("\n  indexes {\n");
        for ix in rest {
            out.push_str("    ");
            out.push_str(&ix.to_dbml_line());
            out.push('\n');
        }
        out.push_str("  }\n");
    }
    out.push_str("}\n");
    out
}

/// `name` pode vir qualificado.
fn enum_block(name: &str, values: &[String]) -> String {
    let mut out = format!("Enum {} {{\n", type_ident(name));
    for v in values {
        out.push_str("  ");
        out.push_str(&format_ident(v));
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

fn ref_line(r: &Ref) -> String {
    let ep = |e: &Endpoint| {
        let cols: Vec<String> = e.cols().iter().map(|c| format_ident(c)).collect();
        let cols = match cols.as_slice() {
            [one] => one.clone(),
            many => format!("({})", many.join(", ")),
        };
        format!("{}.{cols}", qualified_ident(e.schema.as_deref(), &e.table))
    };
    let unnamed = Ref {
        name: None,
        ..r.clone()
    };
    let name = r
        .name
        .as_deref()
        .filter(|n| *n != naming::foreign_key_name(&unnamed))
        .map(|n| format!(" {}", format_ident(n)))
        .unwrap_or_default();
    let actions: Vec<String> = [("delete", r.on_delete), ("update", r.on_update)]
        .into_iter()
        .filter_map(|(k, a)| Some(format!("{k}: {}", a?.as_dbml_str())))
        .collect();
    let actions = if actions.is_empty() {
        String::new()
    } else {
        format!(" [{}]", actions.join(", "))
    };
    format!(
        "Ref{name}: {} {} {}{actions}\n",
        ep(&r.from),
        r.kind.as_dbml_op(),
        ep(&r.to)
    )
}
