//! Copy, paste and duplicate whole tables as plain DBML text.
//!
//! The clipboard carries valid DBML, so it can be pasted into another file or any text editor.
//! Relations survive only between the copied tables: an endpoint outside the selection would
//! point to a table that may not exist where the text is pasted.

use crate::enums::format_ident;
use crate::eol::LineEnding;
use crate::model::{
    append_block, apply, bare_table_name, header_tokens, range, setting_is, settings,
    table_header_name, table_name_range, table_qualified_name,
};
use crate::table::duplicate_table;
use dbml_syntax::{
    SyntaxKind, SyntaxNode, SyntaxToken, child_tokens, descendant_tokens, parse, unquote,
};
use std::collections::HashSet;
use std::ops::Range;

type Edit = (Range<usize>, String);

const COPY_SUFFIX: &str = "_copy";
const DEFAULT_SCHEMA_PREFIX: &str = "public.";
const SETTING_REF: &str = "ref";

/// Result of [`paste_tables`] and [`duplicate_tables`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedTables {
    /// Full document text after the operation.
    pub text: String,
    /// `(name in the copied text, name in the document)` of each new table, in order.
    pub tables: Vec<(String, String)>,
}

/// A table taking part in the operation and how it must be cited afterwards.
struct Member {
    node: SyntaxNode,
    name: String,
    alias: Option<String>,
    /// New citation (`schema.name`, quoted when needed); `None` keeps the original text.
    cite_as: Option<String>,
}

/// Table part of a relation endpoint (`table.col`, `schema.table.(a, b)`).
struct Endpoint {
    table: String,
    range: Range<usize>,
}

fn of_kind(root: &SyntaxNode, kind: SyntaxKind) -> impl Iterator<Item = SyntaxNode> {
    root.children().filter(move |n| n.kind() == kind)
}

fn is_name(t: &SyntaxToken) -> bool {
    matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str)
}

fn is_dot(t: Option<&SyntaxToken>) -> bool {
    t.is_some_and(|t| t.text() == ".")
}

fn canonical(name: &str) -> &str {
    name.strip_prefix(DEFAULT_SCHEMA_PREFIX).unwrap_or(name)
}

fn node_range(n: &SyntaxNode) -> Range<usize> {
    usize::from(n.text_range().start())..usize::from(n.text_range().end())
}

fn shift(edits: Vec<Edit>, by: usize) -> Vec<Edit> {
    edits
        .into_iter()
        .map(|(r, s)| (r.start - by..r.end - by, s))
        .collect()
}

/// Text of `n` with absolute `edits` applied.
fn rewritten(text: &str, n: &SyntaxNode, edits: Vec<Edit>) -> String {
    let r = node_range(n);
    let start = r.start;
    apply(&text[r], shift(edits, start))
}

/// Alias token of a table header, with the range of ` as alias` after the name.
fn alias_of(t: &SyntaxNode) -> Option<(String, Range<usize>)> {
    let name_end = table_name_range(t)?.end;
    let head = header_tokens(t);
    let after = head.iter().position(|k| range(k).start >= name_end)?;
    let (kw, alias) = (head.get(after)?, head.get(after + 1)?);
    (kw.text().eq_ignore_ascii_case("as") && is_name(alias)).then(|| {
        (
            unquote(alias.text()).to_string(),
            name_end..range(alias).end,
        )
    })
}

fn members(nodes: impl Iterator<Item = SyntaxNode>) -> Vec<Member> {
    nodes
        .filter_map(|node| {
            Some(Member {
                name: table_qualified_name(&node)?,
                alias: alias_of(&node).map(|(a, _)| a),
                cite_as: None,
                node,
            })
        })
        .collect()
}

/// Member cited as `cited`: by name first, then alias, then bare name of a schema-qualified table.
fn resolve<'a>(members: &'a [Member], cited: &str) -> Option<&'a Member> {
    members
        .iter()
        .find(|m| canonical(&m.name) == canonical(cited))
        .or_else(|| members.iter().find(|m| m.alias.as_deref() == Some(cited)))
        .or_else(|| {
            (!cited.contains('.'))
                .then(|| members.iter().find(|m| bare_table_name(&m.name) == cited))
                .flatten()
        })
}

/// Relation endpoints in `toks`, stopping at the settings bracket.
fn endpoints(toks: &[SyntaxToken]) -> Vec<Endpoint> {
    let end = toks
        .iter()
        .position(|t| t.kind() == SyntaxKind::LBracket)
        .unwrap_or(toks.len());
    let toks = &toks[..end];
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !is_name(&toks[i]) {
            i += 1;
            continue;
        }
        let mut names = vec![&toks[i]];
        let mut next = i + 1;
        while is_dot(toks.get(next)) && toks.get(next + 1).is_some_and(is_name) {
            names.push(&toks[next + 1]);
            next += 2;
        }
        // `t.(a, b)`: every name is the table and the columns are inside the parentheses
        let composite = is_dot(toks.get(next))
            && toks
                .get(next + 1)
                .is_some_and(|t| t.kind() == SyntaxKind::LParen);
        if composite {
            while next < toks.len() && toks[next].kind() != SyntaxKind::RParen {
                next += 1;
            }
        } else {
            names.pop();
        }
        if let (Some(first), Some(last)) = (names.first(), names.last()) {
            out.push(Endpoint {
                table: names
                    .iter()
                    .map(|k| unquote(k.text()))
                    .collect::<Vec<_>>()
                    .join("."),
                range: range(first).start..range(last).end,
            });
        }
        i = next;
    }
    out
}

/// Edits pointing `ends` at the members' new names; `None` when an endpoint is not a member.
fn retarget(ends: &[Endpoint], members: &[Member]) -> Option<Vec<Edit>> {
    let mut edits = Vec::new();
    for e in ends {
        if let Some(new) = &resolve(members, &e.table)?.cite_as {
            edits.push((e.range.clone(), new.clone()));
        }
    }
    Some(edits)
}

/// Retargets the inline `ref:` settings of the columns of `n`, dropping those that leave the set.
fn inline_ref_edits(text: &str, n: &SyntaxNode, members: &[Member]) -> Vec<Edit> {
    let mut edits = Vec::new();
    for c in of_kind(n, SyntaxKind::Column) {
        let Some(set) = settings(&child_tokens(&c)) else {
            continue;
        };
        let mut dropped = false;
        let mut kept = Vec::new();
        let mut inner = Vec::new();
        for part in set.parts.iter().filter(|p| !p.is_empty()) {
            if setting_is(part, SETTING_REF) {
                let Some(e) = retarget(&endpoints(&part[1..]), members) else {
                    dropped = true;
                    continue;
                };
                inner.extend(e);
            }
            kept.push(range(&part[0]).start..range(&part[part.len() - 1]).end);
        }
        if !dropped {
            edits.extend(inner);
            continue;
        }
        let (open, close) = (range(&set.open).start, range(&set.close).end);
        if kept.is_empty() {
            let before = text[..open].trim_end_matches([' ', '\t']).len();
            edits.push((before..close, String::new()));
            continue;
        }
        let parts: Vec<String> = kept
            .into_iter()
            .map(|r| {
                let mine: Vec<Edit> = inner
                    .iter()
                    .filter(|(e, _)| r.contains(&e.start))
                    .cloned()
                    .collect();
                let start = r.start;
                apply(&text[r], shift(mine, start))
            })
            .collect();
        edits.push((open..close, format!("[{}]", parts.join(", "))));
    }
    edits
}

fn ref_name(r: &SyntaxNode) -> Option<(String, Range<usize>)> {
    let toks = descendant_tokens(r);
    let (kw, name) = (toks.first()?, toks.get(1)?);
    is_name(name).then(|| {
        (
            unquote(name.text()).to_string(),
            range(kw).end..range(name).end,
        )
    })
}

/// Text of the top-level `Ref` `r` retargeted to the members, or `None` when it leaves the set.
fn top_ref_text(
    text: &str,
    r: &SyntaxNode,
    members: &[Member],
    taken_names: &HashSet<String>,
) -> Option<String> {
    let toks = descendant_tokens(r);
    let body = toks
        .iter()
        .position(|t| matches!(t.kind(), SyntaxKind::Colon | SyntaxKind::LBrace))?;
    let ends = endpoints(&toks[body + 1..]);
    if ends.is_empty() {
        return None;
    }
    let mut edits = retarget(&ends, members)?;
    if let Some((name, span)) = ref_name(r)
        && taken_names.contains(&name)
    {
        edits.push((span, String::new()));
    }
    Some(rewritten(text, r, edits).trim().to_string())
}

/// Dotted names in `toks` up to the settings, as written in a column type.
fn column_type(c: &SyntaxNode) -> String {
    child_tokens(c)
        .iter()
        .skip(1)
        .take_while(|t| !matches!(t.kind(), SyntaxKind::LBracket | SyntaxKind::LParen))
        .map(|t| unquote(t.text()).to_string())
        .collect()
}

fn names_of(root: &SyntaxNode, kind: SyntaxKind) -> HashSet<String> {
    of_kind(root, kind)
        .filter_map(|n| table_qualified_name(&n))
        .map(|n| canonical(&n).to_string())
        .collect()
}

/// DBML text of `tables`, in document order, ready for the clipboard.
///
/// Brings the relations among them and the enums and `TablePartial`s they use. Inline refs to
/// other tables are dropped. `None` when no table was found.
#[must_use]
pub fn copy_tables(text: &str, tables: &[&str]) -> Option<String> {
    let text = text.replace("\r\n", "\n");
    let root = parse(&text).syntax();
    let wanted: HashSet<&str> = tables.iter().map(|t| canonical(t)).collect();
    let members: Vec<Member> = members(of_kind(&root, SyntaxKind::Table))
        .into_iter()
        .filter(|m| wanted.contains(canonical(&m.name)))
        .collect();
    if members.is_empty() {
        return None;
    }
    let injected: HashSet<String> = members
        .iter()
        .flat_map(|m| of_kind(&m.node, SyntaxKind::Injection))
        .filter_map(|n| crate::model::injection_name(&n))
        .collect();
    let partials: Vec<SyntaxNode> = of_kind(&root, SyntaxKind::TablePartial)
        .filter(|p| table_header_name(p).is_some_and(|(_, t)| injected.contains(unquote(t.text()))))
        .collect();
    let types: HashSet<String> = members
        .iter()
        .map(|m| &m.node)
        .chain(&partials)
        .flat_map(|n| of_kind(n, SyntaxKind::Column))
        .map(|c| canonical(&column_type(&c)).to_string())
        .collect();
    let enums = of_kind(&root, SyntaxKind::Enum)
        .filter(|e| table_qualified_name(e).is_some_and(|n| types.contains(canonical(&n))));
    let no_names = HashSet::new();
    let mut blocks: Vec<String> = enums
        .map(|n| text[node_range(&n)].trim().to_string())
        .collect();
    blocks.extend(
        partials
            .iter()
            .chain(members.iter().map(|m| &m.node))
            .map(|n| rewritten(&text, n, inline_ref_edits(&text, n, &members))),
    );
    let refs: Vec<String> = of_kind(&root, SyntaxKind::Ref)
        .filter_map(|r| top_ref_text(&text, &r, &members, &no_names))
        .collect();
    if !refs.is_empty() {
        blocks.push(refs.join("\n"));
    }
    Some(format!("{}\n", blocks.join("\n\n")))
}

/// First free name for a pasted table: its own, then `<name>_copy`, `<name>_copy_2`...
fn free_name(name: &str, taken: &HashSet<String>) -> String {
    let base = format!("{name}{COPY_SUFFIX}");
    std::iter::once(name.to_string())
        .chain(std::iter::once(base.clone()))
        .chain((2..=taken.len() + 2).map(|i| format!("{base}_{i}")))
        .find(|n| !taken.contains(canonical(n)))
        .unwrap_or(base)
}

/// Appends the tables found in `clip` (DBML text) to `text`.
///
/// A table whose name is taken is renamed and the pasted relations follow it. Enums and
/// `TablePartial`s come along only when the document has none with the same name; relations to
/// tables outside `clip` are dropped. `None` when `clip` has no table.
#[must_use]
pub fn paste_tables(text: &str, clip: &str) -> Option<PastedTables> {
    let eol = LineEnding::detect(text);
    let text = text.replace("\r\n", "\n");
    let clip = clip.replace("\r\n", "\n");
    let doc = parse(&text).syntax();
    let clip_root = parse(&clip).syntax();
    let mut members = members(of_kind(&clip_root, SyntaxKind::Table));
    if members.is_empty() {
        return None;
    }

    let mut taken = names_of(&doc, SyntaxKind::Table);
    let mut taken_aliases: HashSet<String> = of_kind(&doc, SyntaxKind::Table)
        .filter_map(|t| alias_of(&t).map(|(a, _)| a))
        .chain(taken.iter().cloned())
        .collect();
    let mut created = Vec::new();
    let mut header_edits = Vec::new();
    for m in &mut members {
        let new_name = free_name(&m.name, &taken);
        taken.insert(canonical(&new_name).to_string());
        let renamed = new_name != m.name;
        let mut edits = Vec::new();
        if renamed && let Some((_, tok)) = table_header_name(&m.node) {
            edits.push((range(&tok), format_ident(bare_table_name(&new_name))));
        }
        let mut dropped_alias = false;
        if let Some((alias, span)) = alias_of(&m.node) {
            dropped_alias = renamed || !taken_aliases.insert(alias);
            if dropped_alias {
                edits.push((span, String::new()));
            }
        }
        if renamed || dropped_alias {
            m.cite_as = Some(
                new_name
                    .split('.')
                    .map(format_ident)
                    .collect::<Vec<_>>()
                    .join("."),
            );
        }
        created.push((m.name.clone(), new_name));
        header_edits.push(edits);
    }

    let mut blocks = Vec::new();
    for kind in [SyntaxKind::Enum, SyntaxKind::TablePartial] {
        let mut present = names_of(&doc, kind);
        for n in of_kind(&clip_root, kind) {
            if table_qualified_name(&n)
                .is_some_and(|name| present.insert(canonical(&name).to_string()))
            {
                blocks.push(rewritten(&clip, &n, inline_ref_edits(&clip, &n, &members)));
            }
        }
    }
    for (m, mut edits) in members.iter().zip(header_edits) {
        edits.extend(inline_ref_edits(&clip, &m.node, &members));
        blocks.push(rewritten(&clip, &m.node, edits));
    }
    let ref_names: HashSet<String> = of_kind(&doc, SyntaxKind::Ref)
        .filter_map(|r| ref_name(&r).map(|(n, _)| n))
        .collect();
    let refs: Vec<String> = of_kind(&clip_root, SyntaxKind::Ref)
        .filter_map(|r| top_ref_text(&clip, &r, &members, &ref_names))
        .collect();
    if !refs.is_empty() {
        blocks.push(refs.join("\n"));
    }
    let block = format!("{}\n", blocks.join("\n\n"));
    Some(PastedTables {
        text: eol.apply(&append_block(&text, &block)),
        tables: created,
    })
}

/// Duplicates `tables`: a single one right after the original, several as a copy and paste that
/// keeps the relations among the copies. `None` when no table was found.
#[must_use]
pub fn duplicate_tables(text: &str, tables: &[&str]) -> Option<PastedTables> {
    if let [table] = tables {
        let (patch, name) = duplicate_table(text, table).ok()?;
        return Some(PastedTables {
            text: patch.apply(text),
            tables: vec![((*table).to_string(), name)],
        });
    }
    paste_tables(text, &copy_tables(text, tables)?)
}

#[cfg(test)]
mod tests;
