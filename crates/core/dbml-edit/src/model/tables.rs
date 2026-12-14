//! Edições de tabela inteira: criar, remover e renomear.

use super::dependents::{
    drop_orphan_metadata, remove_column_dependents, remove_table_dependents, rename_table_edits,
};
use super::*;

/// Appends a new `Table name { id int [pk] }` block to `text`.
#[must_use]
pub(crate) fn add_table(text: &str, name: &str) -> String {
    append_block(text, &format!("Table {name} {{\n  id int [pk]\n}}\n"))
}

/// Remove a tabela, as `Ref:` de topo que a citam, as colunas FK `id_<name>` nas tabelas filhas e a sua linha em grupos.
#[must_use]
pub(crate) fn delete_table(text: &str, name: &str) -> String {
    let bare_name = bare_table_name(name);
    let fk_prefix = format!("id_{bare_name}");
    let fk_cols_to_remove: Vec<(String, String)> = parse(text)
        .syntax()
        .children()
        .filter(|n| n.kind() == SyntaxKind::Ref)
        .filter_map(|r| parse_top_ref_endpoints(&r))
        .filter(|(ft, fc, tt, _)| tt == name && ft != name && fc.starts_with(&fk_prefix))
        .map(|(ft, fc, _, _)| (ft, fc))
        .collect();

    // Primeiro sai quem cita a tabela e as colunas FK; as declarações saem em seguida.
    let cleaned = fk_cols_to_remove
        .iter()
        .fold(remove_table_dependents(text, name), |acc, (t, c)| {
            remove_column_dependents(&acc, t, c)
        });
    let root = parse(&cleaned).syntax();
    let mut edits = Vec::new();
    if let Some(t) = find_table(&root, name) {
        let mut r = line_of(
            &cleaned,
            usize::from(t.text_range().start())..usize::from(t.text_range().end()),
        );
        if cleaned[..r.start].ends_with("\n\n") {
            r.start -= 1;
        }
        edits.push((r, String::new()));
    }
    for r in root.children().filter(|n| n.kind() == SyntaxKind::Ref) {
        if let Some((ft, _, tt, _)) = parse_top_ref_endpoints(&r)
            && (ft == name || tt == name)
        {
            edits.push((
                line_of(
                    &cleaned,
                    usize::from(r.text_range().start())..usize::from(r.text_range().end()),
                ),
                String::new(),
            ));
        }
    }
    for (ft, fc) in fk_cols_to_remove {
        if let Some(t_node) = find_table(&root, &ft)
            && let Some(c_node) = find_column(&t_node, &fc)
        {
            edits.push((
                line_of(
                    &cleaned,
                    usize::from(c_node.text_range().start())
                        ..usize::from(c_node.text_range().end()),
                ),
                String::new(),
            ));
        }
    }
    let out = drop_orphan_metadata(text, &apply(&cleaned, edits));
    crate::ungroup_table(&out, name)
}

/// Renomeia a tabela no cabeçalho, em `tabela.coluna` (refs de topo e inline), colunas FK `id_<old>` e nos grupos.
#[must_use]
pub(crate) fn rename_table(text: &str, old: &str, new: &str) -> String {
    let root = parse(text).syntax();
    let mut edits = Vec::new();
    if let Some(t) = find_table(&root, old) {
        edits.extend(table_name_range(&t).map(|r| (r, new.to_string())));
        edits.extend(rename_table_edits(&root, &t, new));
    }
    let toks: Vec<_> = root
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia())
        .collect();
    if let Some((old_s, old_t)) = old.split_once('.') {
        for w in toks.windows(5) {
            if unquote(w[0].text()) == old_s
                && w[1].text() == "."
                && unquote(w[2].text()) == old_t
                && w[3].text() == "."
            {
                let start = usize::from(w[0].text_range().start());
                let end = usize::from(w[2].text_range().end());
                edits.push((start..end, new.to_string()));
            }
        }
    } else {
        for (i, w) in toks.windows(2).enumerate() {
            let prev_is_dot = i > 0 && toks[i - 1].text() == ".";
            let next_after_col_is_dot = toks.get(i + 3).is_some_and(|t| t.text() == ".");
            if !prev_is_dot
                && !next_after_col_is_dot
                && unquote(w[0].text()) == old
                && w[1].text() == "."
            {
                edits.push((range(&w[0]), new.to_string()));
            }
        }
    }
    for g in root
        .children()
        .filter(|n| n.kind() == SyntaxKind::TableGroup)
    {
        for line in g.children().filter(|n| n.kind() == SyntaxKind::Column) {
            let ltoks = sig(&line);
            if let Some((old_s, old_t)) = old.split_once('.') {
                if ltoks.len() >= 3
                    && unquote(ltoks[0].text()) == old_s
                    && ltoks[1].text() == "."
                    && unquote(ltoks[2].text()) == old_t
                {
                    let start = usize::from(ltoks[0].text_range().start());
                    let end = usize::from(ltoks[2].text_range().end());
                    edits.push((start..end, new.to_string()));
                }
            } else if let Some(k) = ltoks.first().filter(|k| unquote(k.text()) == old) {
                edits.push((range(k), new.to_string()));
            }
        }
    }
    let mut out = apply(text, edits);
    // Se alguma tabela possui coluna `id_<old>`, renomeia para `id_<new>` atualizando também as Refs
    let old_bare = bare_table_name(old);
    let new_bare = bare_table_name(new);
    if old_bare != new_bare {
        let old_fk = format!("id_{old_bare}");
        let new_fk = format!("id_{new_bare}");
        let root2 = parse(&out).syntax();
        let tables_with_fk: Vec<String> = tables(&root2)
            .filter_map(|t| {
                let tname = table_qualified_name(&t)?;
                find_column(&t, &old_fk).map(|_| tname)
            })
            .collect();
        for tname in tables_with_fk {
            if let Some(updated) = rename_column(&out, &tname, &old_fk, &new_fk) {
                out = updated;
            }
        }
    }
    out
}
