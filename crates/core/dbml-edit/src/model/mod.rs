//! Edições estruturais feitas pela UI (canvas/inspector). Cada função devolve o texto
//! novo tocando só o necessário; comentários e formatação do resto ficam intactos.

mod columns;
mod dependents;
mod refs;
mod tables;
#[cfg(test)]
mod tests;

pub use columns::{FkTarget, fk_target};
pub(crate) use columns::{
    add_column, add_column_preset, add_fk_ref, delete_column, delete_inherited_column,
    rename_column, set_column_flag, set_column_type,
};
pub(crate) use dependents::{
    block_range, effective_columns, header_tokens, records_header_columns, remove_list_item,
    setting_is, settings,
};
pub use refs::LinkError;
pub use refs::RefUpdate;
use refs::parse_top_ref_endpoints;
pub(crate) use refs::{add_ref, delete_ref, link_columns, link_tables, update_ref};
pub(crate) use tables::{add_table, delete_table, rename_table};

use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as sig, parse, unquote};
use schema::{RefAction, RefKind};
use std::ops::Range;

pub(crate) fn range(t: &SyntaxToken) -> Range<usize> {
    usize::from(t.text_range().start())..usize::from(t.text_range().end())
}

fn tables(root: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    root.children().filter(|n| n.kind() == SyntaxKind::Table)
}

pub(crate) fn bare_table_name(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, t)| t)
}

/// Returns `(optional_schema_token, table_name_token)` from a `Table` header.
pub(crate) fn table_header_name(t: &SyntaxNode) -> Option<(Option<SyntaxToken>, SyntaxToken)> {
    let mut header = t
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .take_while(|k| k.kind() != SyntaxKind::LBrace);
    // Skip the `Table` keyword.
    header.find(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))?;
    let first = header.next()?;
    if !matches!(first.kind(), SyntaxKind::Ident | SyntaxKind::Str) {
        return None;
    }
    match (header.next(), header.next()) {
        (Some(dot), Some(second))
            if dot.text() == "."
                && matches!(second.kind(), SyntaxKind::Ident | SyntaxKind::Str) =>
        {
            Some((Some(first), second))
        }
        _ => Some((None, first)),
    }
}

pub(crate) fn table_qualified_name(t: &SyntaxNode) -> Option<String> {
    let (schema_tok, name_tok) = table_header_name(t)?;
    let name = unquote(name_tok.text());
    Some(match schema_tok {
        Some(s) => format!("{}.{name}", unquote(s.text())),
        None => name.to_string(),
    })
}

pub(crate) fn table_name_range(t: &SyntaxNode) -> Option<Range<usize>> {
    let (schema_tok, name_tok) = table_header_name(t)?;
    let start = schema_tok.as_ref().map_or_else(
        || usize::from(name_tok.text_range().start()),
        |s| usize::from(s.text_range().start()),
    );
    Some(start..usize::from(name_tok.text_range().end()))
}

pub(crate) fn find_table(root: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    if let Some(exact) = tables(root).find(|t| table_qualified_name(t).as_deref() == Some(name)) {
        return Some(exact);
    }
    if !name.contains('.') {
        return tables(root)
            .find(|t| table_header_name(t).is_some_and(|(_, tbl)| unquote(tbl.text()) == name));
    }
    None
}

/// Nomes (sem aspas) das colunas de uma tabela, na ordem do texto.
pub(crate) fn column_names(t: &SyntaxNode) -> Vec<String> {
    t.children()
        .filter(|n| n.kind() == SyntaxKind::Column)
        .filter_map(|c| sig(&c).first().map(|k| unquote(k.text()).to_string()))
        .collect()
}

pub(crate) fn find_column(t: &SyntaxNode, col: &str) -> Option<SyntaxNode> {
    t.children()
        .filter(|n| n.kind() == SyntaxKind::Column)
        .find(|c| sig(c).first().is_some_and(|k| unquote(k.text()) == col))
}

/// Finds a top-level `TablePartial` node by name.
pub(crate) fn find_table_partial(root: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    root.children()
        .filter(|n| n.kind() == SyntaxKind::TablePartial)
        .find(|p| table_header_name(p).is_some_and(|(_, tok)| unquote(tok.text()) == name))
}

/// Returns the partial name referenced by a `SyntaxKind::Injection` (`~name`) node.
pub(crate) fn injection_name(node: &SyntaxNode) -> Option<String> {
    sig(node)
        .iter()
        .find(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .map(|k| unquote(k.text()).to_string())
}

/// Resolves the effective CST column node for `col` in table `t` (D4).
///
/// Checks local columns first; if absent, searches injected `TablePartial`s from last to first.
/// Returns `(column_node, Some(partial_name))` when inherited, or `(column_node, None)` when local.
pub(crate) fn find_effective_column(
    root: &SyntaxNode,
    t: &SyntaxNode,
    col: &str,
) -> Option<(SyntaxNode, Option<String>)> {
    if let Some(local) = find_column(t, col) {
        return Some((local, None));
    }
    let injections: Vec<String> = t
        .children()
        .filter(|n| n.kind() == SyntaxKind::Injection)
        .filter_map(|n| injection_name(&n))
        .collect();
    for pname in injections.into_iter().rev() {
        if let Some(pnode) = find_table_partial(root, &pname)
            && let Some(cnode) = find_column(&pnode, col)
        {
            return Some((cnode, Some(pname)));
        }
    }
    None
}

/// Returns all tables that inject `~partial_name` and do not locally override `col`.
pub(crate) fn tables_inheriting_column(
    root: &SyntaxNode,
    partial_name: &str,
    col: &str,
) -> Vec<(SyntaxNode, String)> {
    tables(root)
        .filter_map(|t| {
            let injects = t
                .children()
                .filter(|n| n.kind() == SyntaxKind::Injection)
                .any(|n| injection_name(&n).as_deref() == Some(partial_name));
            if !injects || find_column(&t, col).is_some() {
                return None;
            }
            let qname = table_qualified_name(&t)?;
            Some((t, qname))
        })
        .collect()
}

/// Aplica substituições (intervalo → texto), da última para a primeira.
pub(crate) fn apply(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    edits.dedup_by_key(|(r, _)| r.start);
    let mut out = text.to_string();
    for (r, s) in edits {
        out.replace_range(r, &s);
    }
    out
}

/// Linha inteira (com o `\n`) que contém o intervalo.
pub(crate) fn line_of(text: &str, r: Range<usize>) -> Range<usize> {
    let start = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[r.end..]
        .find('\n')
        .map_or(text.len(), |i| r.end + i + 1);
    start..end
}

pub(crate) fn append_block(text: &str, block: &str) -> String {
    let mut out = text.trim_end_matches('\n').to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(block);
    out
}

/// Primeiro nome livre `base`, `base_2`, `base_3`...
#[must_use]
pub fn unique_table_name(text: &str, base: &str) -> String {
    let root = parse(text).syntax();
    let taken: Vec<String> = tables(&root)
        .filter_map(|t| table_qualified_name(&t))
        .collect();
    std::iter::once(base.to_string())
        .chain((2..=taken.len() + 2).map(|i| format!("{base}_{i}")))
        .find(|n| !taken.contains(n))
        .unwrap_or_else(|| format!("{base}_{}", taken.len() + 2))
}

/// Primeiro nome de coluna livre na tabela.
#[must_use]
pub fn unique_column_name(text: &str, table: &str, base: &str) -> String {
    let root = parse(text).syntax();
    let taken: Vec<String> = find_table(&root, table)
        .map(|t| {
            t.children()
                .filter(|n| n.kind() == SyntaxKind::Column)
                .filter_map(|c| sig(&c).first().map(|k| unquote(k.text()).to_string()))
                .collect()
        })
        .unwrap_or_default();
    std::iter::once(base.to_string())
        .chain((2..=taken.len() + 2).map(|i| format!("{base}_{i}")))
        .find(|n| !taken.contains(n))
        .unwrap_or_else(|| format!("{base}_{}", taken.len() + 2))
}

/// Descobre a coluna PK (ou primeira coluna) de `table` e seu tipo `(nome_col, tipo)`.
pub(crate) fn primary_key_of(root: &SyntaxNode, table: &str) -> Option<(String, String)> {
    let t = find_table(root, table)?;
    let mut first_col: Option<(String, String)> = None;
    for c in t.children().filter(|n| n.kind() == SyntaxKind::Column) {
        let toks = sig(&c);
        let name = unquote(toks.first()?.text()).to_string();
        let mut ty = String::new();
        let mut i = 1;
        while i < toks.len() && toks[i].kind() != SyntaxKind::LBracket {
            ty.push_str(toks[i].text());
            i += 1;
        }
        if ty.is_empty() {
            ty = "int".to_string();
        }
        let is_pk = toks[i..].iter().any(|k| {
            k.text().eq_ignore_ascii_case("pk") || k.text().eq_ignore_ascii_case("primary")
        });
        if is_pk {
            return Some((name, ty));
        }
        if first_col.is_none() {
            first_col = Some((name, ty));
        }
    }
    first_col
}
