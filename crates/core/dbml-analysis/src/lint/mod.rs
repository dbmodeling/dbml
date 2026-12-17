//! Diagnostics (lint) with byte ranges for editor underlining.

mod dbml2026;
mod refs;
mod settings;
#[cfg(test)]
mod tests;
mod types;

use dbml_syntax::{
    SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as sig_tokens, parse, unquote,
};
use settings::{ColumnFlags, EnumContext, check_column_settings, collect_index_uniques};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use types::{check_column_type, collect_enums, levenshtein};

/// Severity level of a [`Diagnostic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Syntax or semantic error that breaks schema validity.
    Error,
    /// Non-fatal issue such as a missing primary key or type mismatch.
    Warning,
    /// Informational hint.
    Info,
}

/// A lint diagnostic with a byte range in the DBML source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Byte range in the source text spanned by this diagnostic.
    pub range: Range<usize>,
    /// Diagnostic severity.
    pub severity: Severity,
    /// Human-readable diagnostic message.
    pub message: String,
}

fn diag(range: Range<usize>, severity: Severity, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        range,
        severity,
        message: message.into(),
    }
}

fn range(t: &SyntaxToken) -> Range<usize> {
    usize::from(t.text_range().start())..usize::from(t.text_range().end())
}

/// Top-level keywords valid in DBML.
const KNOWN_TOP: [&str; 9] = [
    "enum",
    "project",
    "tablegroup",
    "tablepartial",
    "note",
    "records",
    "dep",
    "metadata",
    "diagramview",
];

/// Palavras-chave de topo sugeridas quando o texto solto é um erro de digitação (`Tabel`).
const SUGGESTED_KEYWORDS: [&str; 6] = ["Table", "Enum", "Ref", "TableGroup", "Project", "Note"];
/// Distância de edição máxima entre o texto solto e a palavra-chave sugerida.
const MAX_KEYWORD_EDIT_DISTANCE: usize = 2;

/// Índice das tabelas coletado na 1ª passada e consultado pelas passadas seguintes.
#[derive(Default)]
struct TableIndex {
    /// Nome qualificado da tabela → nomes das colunas.
    tables: HashMap<String, HashSet<String>>,
    /// Alias → nome qualificado da tabela.
    aliases: HashMap<String, String>,
    /// (tabela, coluna) → tipo base em minúsculas.
    col_types: HashMap<(String, String), String>,
    /// (tabela, coluna) → flags de unicidade/nulidade/default.
    col_flags: HashMap<(String, String), ColumnFlags>,
    /// Nome do enum em minúsculas (simples e `schema.nome`) → valores declarados.
    enum_values: HashMap<String, Vec<String>>,
}

/// Analyzes `text` and returns syntax and semantic [`Diagnostic`]s.
#[must_use]
pub fn lint(text: &str) -> Vec<Diagnostic> {
    let root = parse(text).syntax();
    let mut out = Vec::new();
    let mut idx = TableIndex::default();
    let enums = collect_enums(text);

    let schema = crate::analyze(text);
    for e in &schema.enums {
        let values: Vec<String> = e.values.iter().map(|v| v.name.clone()).collect();
        let bare = e.name.to_ascii_lowercase();
        if let Some(s) = &e.schema {
            idx.enum_values
                .insert(format!("{}.{bare}", s.to_ascii_lowercase()), values.clone());
        }
        idx.enum_values.insert(bare, values);
    }

    // 1ª passada: tabelas, colunas, duplicatas, estrutura
    for t in root.children().filter(|n| n.kind() == SyntaxKind::Table) {
        lint_table(&t, &enums, &schema, &mut idx, &mut out);
    }

    // Registra colunas herdadas de TablePartial em `idx` para validação de Refs e Records
    for t in &schema.tables {
        let qn = t.qualified_name();
        let entry = idx.tables.entry(qn.clone()).or_default();
        for c in &t.columns {
            entry.insert(c.name.clone());
            idx.col_types
                .entry((qn.clone(), c.name.clone()))
                .or_insert_with(|| c.ty.to_ascii_lowercase());
            if c.pk || c.unique {
                idx.col_flags
                    .entry((qn.clone(), c.name.clone()))
                    .or_default()
                    .is_unique_capable = true;
            }
        }
    }

    // 2ª passada: referências (topo e inline)
    refs::lint_refs(&root, &idx, &mut out);

    // Validação de TableGroup (tabelas inexistentes ou cabeçalho malformado)
    for g in root
        .children()
        .filter(|n| n.kind() == SyntaxKind::TableGroup)
    {
        lint_table_group(&g, &idx, &mut out);
    }

    // Validação DBML 2025–2026: TablePartial, Records, Custom Properties/Metadata, Dep
    dbml2026::lint_partials(&root, &mut out);
    dbml2026::lint_records(&root, &schema, &idx, &mut out);
    dbml2026::lint_custom_properties_and_metadata(&root, &schema, &mut out);
    dbml2026::lint_deps(&root, &schema, &mut out);

    // 3ª passada: texto solto no topo que não é construção conhecida
    lint_stray_text(&root, &mut out);
    out.sort_by_key(|d| d.range.start);
    out
}

/// Estrutura de uma tabela: nome, chaves, duplicatas, colunas e PK; registra-a em `idx`.
fn lint_table(
    t: &SyntaxNode,
    enums: &HashSet<String>,
    schema: &schema::Schema,
    idx: &mut TableIndex,
    out: &mut Vec<Diagnostic>,
) {
    let toks = sig_tokens(t);
    let head: Vec<_> = t
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .collect();
    let Some(name_tok) = head
        .iter()
        .find(|k| k.kind() != SyntaxKind::Ident || !k.text().eq_ignore_ascii_case("table"))
        .filter(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
    else {
        out.push(diag(
            range(&toks[0]),
            Severity::Error,
            "Table without a name",
        ));
        return;
    };
    let before_brace: Vec<_> = head
        .iter()
        .take_while(|k| k.kind() != SyntaxKind::LBrace)
        .cloned()
        .collect();
    let (t_schema, t_name, t_alias) = crate::cst::parse_qualified_header(&before_brace, "table");
    let name = match (&t_schema, &t_name) {
        (Some(s), Some(n)) => format!("{s}.{n}"),
        (None, Some(n)) => n.clone(),
        _ => unquote(name_tok.text()).to_string(),
    };
    if let Some(alias) = t_alias {
        idx.aliases.insert(alias, name.clone());
    }
    if !head.iter().any(|k| k.kind() == SyntaxKind::LBrace) {
        out.push(diag(
            range(name_tok),
            Severity::Error,
            format!("Missing `{{` after `Table {name}`"),
        ));
    } else if !head.iter().any(|k| k.kind() == SyntaxKind::RBrace) {
        out.push(diag(
            range(name_tok),
            Severity::Error,
            format!("Table `{name}` was not closed with `}}`"),
        ));
    }
    if idx.tables.contains_key(&name) {
        out.push(diag(
            range(name_tok),
            Severity::Error,
            format!("Duplicate table `{name}`"),
        ));
    }
    let mut cols = HashSet::new();
    let mut has_pk = false;
    for c in t.children().filter(|n| n.kind() == SyntaxKind::Column) {
        lint_column(&c, &name, enums, idx, &mut cols, &mut has_pk, out);
    }
    for b in t
        .children()
        .filter(|n| matches!(n.kind(), SyntaxKind::Block | SyntaxKind::Indexes))
    {
        collect_index_uniques(&name, &b, &mut idx.col_flags, &mut has_pk);
    }
    if !has_pk
        && let Some(st) = schema.table(&name)
        && (st.columns.iter().any(|c| c.pk) || st.indexes.iter().any(|i| i.pk))
    {
        has_pk = true;
    }
    if !has_pk && !cols.is_empty() {
        out.push(diag(
            range(name_tok),
            Severity::Info,
            format!("`{name}` has no primary key"),
        ));
    }
    idx.tables.insert(name, cols);
}

/// Uma coluna da tabela `name`: tipo, duplicata, PK e settings `[...]`.
fn lint_column(
    c: &SyntaxNode,
    name: &str,
    enums: &HashSet<String>,
    idx: &mut TableIndex,
    cols: &mut HashSet<String>,
    has_pk: &mut bool,
    out: &mut Vec<Diagnostic>,
) {
    let ct = sig_tokens(c);
    let Some(first) = ct.first() else { return };
    let cname = unquote(first.text()).to_string();
    // Skip `[]` array brackets directly attached to the type (e.g. `int[]`), while keeping
    // whitespace-separated `[]` as an empty settings block (#226).
    let bracket_pos = {
        let mut i = 1;
        while i < ct.len() {
            if ct[i].kind() == SyntaxKind::LBracket {
                let is_array = i > 1
                    && ct[i - 1].text_range().end() == ct[i].text_range().start()
                    && ct
                        .get(i + 1)
                        .is_some_and(|k| k.kind() == SyntaxKind::RBracket);
                if is_array {
                    i += 2;
                    continue;
                }
                break;
            }
            i += 1;
        }
        (i < ct.len()).then_some(i)
    };
    let ty_toks = match bracket_pos {
        Some(b) => &ct[1..b],
        None => &ct[1..],
    };
    if ty_toks.is_empty() {
        out.push(diag(
            range(first),
            Severity::Error,
            format!("Column `{cname}` has no type"),
        ));
    } else {
        check_column_type(&cname, ty_toks, enums, out);
        idx.col_types.insert(
            (name.to_string(), cname.clone()),
            unquote(ty_toks[0].text()).to_ascii_lowercase(),
        );
    }
    if !cols.insert(cname.clone()) {
        out.push(diag(
            range(first),
            Severity::Error,
            format!("Duplicate column `{cname}` in `{name}`"),
        ));
    }
    if ct
        .iter()
        .any(|k| k.text().eq_ignore_ascii_case("pk") || k.text().eq_ignore_ascii_case("primary"))
    {
        *has_pk = true;
    }
    let flags = if let Some(open) = bracket_pos {
        let enum_name = enum_type_name(ty_toks);
        let enum_ctx = idx
            .enum_values
            .get(&enum_name.to_ascii_lowercase())
            .map(|values| EnumContext {
                name: &enum_name,
                values,
            });
        check_column_settings(&cname, &ct, open, enum_ctx, out)
    } else {
        if let Some(unopened_close) = ct.iter().enumerate().find_map(|(i, k)| {
            (k.kind() == SyntaxKind::RBracket
                && !(i > 0 && ct[i - 1].kind() == SyntaxKind::LBracket))
                .then_some(i)
        }) {
            out.push(diag(
                range(&ct[unopened_close]),
                Severity::Error,
                "Closing bracket `]` without matching `[`",
            ));
        }
        ColumnFlags::default()
    };
    idx.col_flags.insert((name.to_string(), cname), flags);
}

/// Nome do tipo da coluna como escrito, com `schema.` quando qualificado (sem parâmetros).
fn enum_type_name(ty_toks: &[SyntaxToken]) -> String {
    match ty_toks {
        [schema, dot, name, ..] if dot.text() == "." => {
            format!("{}.{}", unquote(schema.text()), unquote(name.text()))
        }
        [first, ..] => unquote(first.text()).to_string(),
        [] => String::new(),
    }
}

/// `TableGroup`: nome, fechamento e existência das tabelas listadas.
fn lint_table_group(g: &SyntaxNode, idx: &TableIndex, out: &mut Vec<Diagnostic>) {
    let toks = sig_tokens(g);
    let head: Vec<_> = g
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .collect();
    let Some(gname_tok) = head
        .iter()
        .find(|k| k.kind() != SyntaxKind::Ident || !k.text().eq_ignore_ascii_case("tablegroup"))
        .filter(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
    else {
        out.push(diag(
            range(&toks[0]),
            Severity::Error,
            "TableGroup without a name",
        ));
        return;
    };
    let gname = unquote(gname_tok.text());
    if !head.iter().any(|k| k.kind() == SyntaxKind::RBrace) {
        out.push(diag(
            range(gname_tok),
            Severity::Error,
            format!("TableGroup `{gname}` was not closed with `}}`"),
        ));
    }
    for item in g.children().filter(|n| n.kind() == SyntaxKind::Column) {
        let it = sig_tokens(&item);
        if let (Some(first), Some(tname)) = (it.first(), crate::cst::qualified_member(&it)) {
            let found = match tname.split_once('.') {
                Some((s, n)) => {
                    refs::resolve_table_key(&idx.tables, &idx.aliases, Some(s), n).is_some()
                }
                None => refs::resolve_table_key(&idx.tables, &idx.aliases, None, &tname).is_some(),
            };
            if !found {
                out.push(diag(
                    range(first),
                    Severity::Error,
                    format!("Table `{tname}` listed in group `{gname}` does not exist"),
                ));
            }
        }
    }
}

/// Palavra-chave de topo parecida (distância de edição 1 a 2) com o texto solto `word`.
fn suggest_keyword(word: &str) -> Option<&'static str> {
    let low = word.to_ascii_lowercase();
    SUGGESTED_KEYWORDS
        .iter()
        .copied()
        .map(|kw| (levenshtein(&low, &kw.to_ascii_lowercase()), kw))
        .filter(|(d, _)| (1..=MAX_KEYWORD_EDIT_DISTANCE).contains(d))
        .min_by_key(|(d, _)| *d)
        .map(|(_, kw)| kw)
}

/// Texto solto no início de linha do topo que não é uma construção DBML conhecida.
///
/// Uma palavra-chave com erro de digitação (`Tabel users { ... }`) vira um único aviso com
/// sugestão, e as linhas do bloco dela são puladas.
fn lint_stray_text(root: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut line_start = true;
    // Profundidade de chaves do bloco pulado; `Some(0)` = ainda procurando o `{` da linha.
    let mut skipping: Option<usize> = None;
    for e in root.children_with_tokens() {
        let rowan::NodeOrToken::Token(t) = e else {
            line_start = false;
            continue;
        };
        if let Some(depth) = skipping {
            match t.kind() {
                SyntaxKind::LBrace => skipping = Some(depth + 1),
                SyntaxKind::RBrace if depth > 0 => {
                    skipping = (depth > 1).then_some(depth - 1);
                }
                SyntaxKind::Newline if depth == 0 => skipping = None,
                _ => {}
            }
            line_start = t.kind() == SyntaxKind::Newline;
            continue;
        }
        if t.kind() == SyntaxKind::Newline {
            line_start = true;
        } else if !t.kind().is_trivia() {
            if line_start
                && !(t.kind() == SyntaxKind::Ident
                    && KNOWN_TOP.contains(&t.text().to_ascii_lowercase().as_str()))
            {
                let suggestion = (t.kind() == SyntaxKind::Ident)
                    .then(|| suggest_keyword(t.text()))
                    .flatten();
                if let Some(kw) = suggestion {
                    out.push(diag(
                        range(&t),
                        Severity::Warning,
                        format!("Unknown keyword `{}`. Did you mean `{kw}`?", t.text()),
                    ));
                    skipping = Some(0);
                } else {
                    out.push(diag(
                        range(&t),
                        Severity::Warning,
                        format!("Unrecognized construct: `{}`", t.text()),
                    ));
                }
            }
            line_start = false;
        }
    }
}
