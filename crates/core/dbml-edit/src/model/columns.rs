//! Edições de coluna: inserir (avulsa ou preset), remover, renomear, tipo e flags.

use super::dependents::{
    drop_orphan_metadata, expand_injection, remove_column_dependents, rename_records_column,
};
use super::*;

/// Aplica um [`crate::ColumnPreset`] a `table`; `None` se a tabela não existe.
/// Retorna o texto inalterado quando todas as colunas do preset já existem.
#[must_use]
pub(crate) fn add_column_preset(
    text: &str,
    table: &str,
    preset: crate::ColumnPreset,
) -> Option<String> {
    let cmd = crate::Command::AddColumnPreset {
        table: table.into(),
        preset,
    };
    crate::edit(text, &cmd).ok().map(|p| p.apply(text))
}

/// Inserts a new column `name ty` into `table`, returning `None` if `table` is missing.
#[must_use]
pub(crate) fn add_column(text: &str, table: &str, name: &str, ty: &str) -> Option<String> {
    let cmd = crate::Command::AddColumn {
        table: table.into(),
        name: name.into(),
        ty: ty.into(),
    };
    crate::edit(text, &cmd).ok().map(|p| p.apply(text))
}

/// Remove a coluna e todas as `Ref:` de topo que referenciam `table.col`.
/// Se a coluna for herdada de um `TablePartial`, remove-a do partial (afetando todas as tabelas).
#[must_use]
pub(crate) fn delete_column(text: &str, table: &str, col: &str) -> Option<String> {
    delete_inherited_column(text, table, col, true)
}

/// Removes `col` from `table`. When `col` is inherited from a `TablePartial`:
/// - `from_partial == true`: deletes the column from the `TablePartial` and cleans up top-level refs
///   for all tables inheriting it.
/// - `from_partial == false`: replaces `~partial` in `table` with the other columns of that partial
///   so only `table` drops `col` while the `TablePartial` and other tables remain intact (D4).
#[must_use]
pub(crate) fn delete_inherited_column(
    text: &str,
    table: &str,
    col: &str,
    from_partial: bool,
) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let (_, origin) = find_effective_column(&root, &t_node, col)?;

    if origin.is_some() && !from_partial {
        let mut out = remove_column_dependents(text, table, col);
        // Esconder a coluna do último partial pode revelar a de um anterior: repete até sumir.
        loop {
            let root = parse(&out).syntax();
            let t_node = find_table(&root, table)?;
            let Some((_, Some(pname))) = find_effective_column(&root, &t_node, col) else {
                break;
            };
            out = expand_injection(&out, &root, &t_node, &pname, col)?;
        }
        let out = remove_top_refs(&out, &[table.to_string()], col);
        return Some(drop_orphan_metadata(text, &out).trim_end().to_string() + "\n");
    }

    let affected_tables: Vec<String> = match origin {
        // Uma tabela que também recebe a coluna de outro partial continua com ela.
        Some(ref pname) => tables_inheriting_column(&root, pname, col)
            .into_iter()
            .filter(|(t, _)| !has_column_from_other_partial(&root, t, pname, col))
            .map(|(_, qn)| qn)
            .collect(),
        None => vec![table.to_string()],
    };
    let cleaned = affected_tables.iter().fold(text.to_string(), |acc, t| {
        remove_column_dependents(&acc, t, col)
    });
    let root = parse(&cleaned).syntax();
    let t_node = find_table(&root, table)?;
    let (c, _) = find_effective_column(&root, &t_node, col)?;
    let line = line_of(
        &cleaned,
        usize::from(c.text_range().start())..usize::from(c.text_range().end()),
    );
    let out = apply(&cleaned, vec![(line, String::new())]);
    let out = remove_top_refs(&out, &affected_tables, col);
    Some(drop_orphan_metadata(text, &out).trim_end().to_string() + "\n")
}

fn has_column_from_other_partial(
    root: &SyntaxNode,
    t: &SyntaxNode,
    partial: &str,
    col: &str,
) -> bool {
    t.children()
        .filter(|n| n.kind() == SyntaxKind::Injection)
        .filter_map(|n| injection_name(&n))
        .filter(|name| name != partial)
        .filter_map(|name| find_table_partial(root, &name))
        .any(|p| find_column(&p, col).is_some())
}

/// Remove os `Ref:` de topo que citam `col` em qualquer uma das `tables`.
fn remove_top_refs(text: &str, tables: &[String], col: &str) -> String {
    let root = parse(text).syntax();
    let edits = root
        .children()
        .filter(|n| n.kind() == SyntaxKind::Ref)
        .filter(|r| {
            parse_top_ref_endpoints(r).is_some_and(|(ft, fc, tt, tc)| {
                tables
                    .iter()
                    .any(|t| (ft == *t && fc == col) || (tt == *t && tc == col))
            })
        })
        .map(|r| {
            let span = usize::from(r.text_range().start())..usize::from(r.text_range().end());
            (line_of(text, span), String::new())
        })
        .collect();
    apply(text, edits)
}

/// Renames column `old` to `new` in `table` (or in its `TablePartial` when inherited) and updates
/// all `table.old` and `indexes` references across every affected table (D4).
#[must_use]
pub(crate) fn rename_column(text: &str, table: &str, old: &str, new: &str) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let (c, origin) = find_effective_column(&root, &t_node, old)?;
    let mut edits = vec![(range(sig(&c).first()?), new.to_string())];

    let mut index_owners: Vec<SyntaxNode> = Vec::new();
    let mut ref_tables: Vec<String> = Vec::new();
    if let Some(ref pname) = origin {
        if let Some(pnode) = find_table_partial(&root, pname) {
            index_owners.push(pnode);
        }
        for (tn, qn) in tables_inheriting_column(&root, pname, old) {
            index_owners.push(tn);
            ref_tables.push(qn);
        }
    } else {
        index_owners.push(t_node);
        ref_tables.push(table.to_string());
    }

    edits.extend(
        ref_tables
            .iter()
            .filter_map(|t| rename_records_column(&root, t, old, new)),
    );

    for owner in &index_owners {
        for idx_block in owner.children().filter(|n| n.kind() == SyntaxKind::Indexes) {
            let idx_toks: Vec<_> = idx_block
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .filter(|k| k.kind() == SyntaxKind::Newline || !k.kind().is_trivia())
                .collect();
            for line in idx_toks.split(|k| k.kind() == SyntaxKind::Newline) {
                let before_bracket = line.iter().take_while(|k| k.kind() != SyntaxKind::LBracket);
                for tok in before_bracket {
                    if matches!(tok.kind(), SyntaxKind::Ident | SyntaxKind::Str)
                        && !tok.text().starts_with('`')
                        && !tok.text().eq_ignore_ascii_case("indexes")
                        && unquote(tok.text()) == old
                    {
                        edits.push((range(tok), new.to_string()));
                    }
                }
            }
        }
    }

    // `tabela.coluna` ou `schema.tabela.coluna` em qualquer lugar para todas as tabelas afetadas
    let toks: Vec<_> = root
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia())
        .collect();
    for target_tbl in &ref_tables {
        if let Some((sch, tbl)) = target_tbl.split_once('.') {
            for w in toks.windows(5) {
                if unquote(w[0].text()) == sch
                    && w[1].text() == "."
                    && unquote(w[2].text()) == tbl
                    && w[3].text() == "."
                    && unquote(w[4].text()) == old
                {
                    edits.push((range(&w[4]), new.to_string()));
                }
            }
        } else {
            for (i, w) in toks.windows(3).enumerate() {
                let prev_is_dot = i > 0 && toks[i - 1].text() == ".";
                if !prev_is_dot
                    && unquote(w[0].text()) == target_tbl
                    && w[1].text() == "."
                    && unquote(w[2].text()) == old
                {
                    edits.push((range(&w[2]), new.to_string()));
                }
            }
        }
    }
    Some(apply(text, edits))
}

/// Updates the data type of column `col` in `table` (or its `TablePartial`) to `ty`.
#[must_use]
pub(crate) fn set_column_type(text: &str, table: &str, col: &str, ty: &str) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let (c, _) = find_effective_column(&root, &t_node, col)?;
    let toks = sig(&c);
    let ty_toks: Vec<_> = toks[1..]
        .iter()
        .take_while(|k| k.kind() != SyntaxKind::LBracket)
        .collect();
    let edit = match (ty_toks.first(), ty_toks.last()) {
        (Some(a), Some(b)) => (
            usize::from(a.text_range().start())..usize::from(b.text_range().end()),
            ty.to_string(),
        ),
        _ => (range(&toks[0]).end..range(&toks[0]).end, format!(" {ty}")),
    };
    Some(apply(text, vec![edit]))
}

/// Destino de uma FK ligada pelo botão do inspetor (#239).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FkTarget {
    /// O nome da coluna indica a tabela (`user_id` -> `users`): `Ref:` para `table.column`.
    Inferred {
        /// Tabela de destino (qualificada).
        table: String,
        /// Coluna PK de destino.
        column: String,
    },
    /// O nome não indica o destino: o usuário escolhe uma destas tabelas (ordem do documento).
    Ambiguous(Vec<String>),
    /// Não há o que oferecer (coluna é a própria PK ou não existe outra tabela): dica de arrastar.
    Unavailable,
}

fn fk_candidates(root: &SyntaxNode, table: &str) -> Vec<String> {
    tables(root)
        .filter_map(|t| table_qualified_name(&t))
        .filter(|q| q != table)
        .collect()
}

fn pk_column_of(root: &SyntaxNode, table: &str) -> String {
    primary_key_of(root, table).map_or_else(|| "id".to_string(), |(c, _)| c)
}

/// Decide o destino de `table.col` como FK, sem nunca chutar a primeira tabela (#239).
///
/// Só infere por nome (`user_id` / `id_user` -> `users`/`user`, `category_id` -> `categories`);
/// fora isso devolve [`FkTarget::Ambiguous`] com as tabelas candidatas.
#[must_use]
pub fn fk_target(text: &str, table: &str, col: &str) -> FkTarget {
    let root = parse(text).syntax();
    let candidates = fk_candidates(&root, table);
    let own_pk = primary_key_of(&root, table).is_some_and(|(c, _)| c == col);
    if candidates.is_empty() || own_pk {
        return FkTarget::Unavailable;
    }
    let lower = col.to_ascii_lowercase();
    let stem = lower
        .strip_suffix("_id")
        .or_else(|| lower.strip_prefix("id_"))
        .unwrap_or("");
    let matched = (!stem.is_empty())
        .then(|| {
            candidates.iter().find(|q| {
                let bare = bare_table_name(q).to_ascii_lowercase();
                bare == stem
                    || bare == format!("{stem}s")
                    || bare == format!("{stem}es")
                    || stem
                        .strip_suffix('y')
                        .is_some_and(|prefix| bare == format!("{prefix}ies"))
            })
        })
        .flatten();
    match matched {
        Some(t) => FkTarget::Inferred {
            table: t.clone(),
            column: pk_column_of(&root, t),
        },
        None => FkTarget::Ambiguous(candidates),
    }
}

/// Cria `Ref: table.col > to_table.<pk>` com o destino escolhido pelo usuário (#239).
/// `None` se a coluna ou a tabela de destino não existe, ou se o destino é a própria tabela.
#[must_use]
pub(crate) fn add_fk_ref(text: &str, table: &str, col: &str, to_table: &str) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    find_effective_column(&root, &t_node, col)?;
    if !fk_candidates(&root, table).iter().any(|q| q == to_table) {
        return None;
    }
    let to_col = pk_column_of(&root, to_table);
    Some(add_ref(text, (table, col), (to_table, &to_col)))
}

/// Liga/desliga `pk`, `not null` ou `unique` nas opções `[...]` da coluna (própria ou herdada).
///
/// Para `fk` com `on == true`, nunca grava `[fk]` (não existe no DBML oficial, #218): cria uma
/// relação `Ref: table.col > destino.pk` quando o nome da coluna indica o destino; senão `None`
/// (a UI pergunta o destino via [`fk_target`] + [`add_fk_ref`]).
#[must_use]
pub(crate) fn set_column_flag(
    text: &str,
    table: &str,
    col: &str,
    flag: &str,
    on: bool,
) -> Option<String> {
    let root = parse(text).syntax();
    let t_node = find_table(&root, table)?;
    let (c, _) = find_effective_column(&root, &t_node, col)?;
    if flag.eq_ignore_ascii_case("fk") && on {
        let FkTarget::Inferred {
            table: to_table,
            column: to_col,
        } = fk_target(text, table, col)
        else {
            return None;
        };
        return Some(add_ref(text, (table, col), (&to_table, &to_col)));
    }
    let toks = sig(&c);
    let open = toks.iter().position(|k| k.kind() == SyntaxKind::LBracket);
    let close = toks.iter().position(|k| k.kind() == SyntaxKind::RBracket);
    let is_flag = |p: &str| {
        let p = p.trim().to_ascii_lowercase();
        p == flag || (flag == "pk" && p == "primary key") || (flag == "not null" && p == "null")
    };
    match (open, close) {
        (Some(o), Some(cl)) if o < cl => {
            let inner =
                usize::from(toks[o].text_range().end())..usize::from(toks[cl].text_range().start());
            let mut parts: Vec<String> = text[inner]
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty() && !is_flag(p))
                .collect();
            if on {
                parts.insert(0, flag.to_string());
            }
            let whole =
                usize::from(toks[o].text_range().start())..usize::from(toks[cl].text_range().end());
            let edit = if parts.is_empty() {
                (
                    text[..whole.start].trim_end().len()..whole.end,
                    String::new(),
                )
            } else {
                (whole, format!("[{}]", parts.join(", ")))
            };
            Some(apply(text, vec![edit]))
        }
        _ if on => {
            let end = usize::from(toks.last()?.text_range().end());
            Some(apply(text, vec![(end..end, format!(" [{flag}]"))]))
        }
        _ => Some(text.to_string()),
    }
}
