//! Edições de relacionamentos (`Ref`): criar, ligar tabelas, remover e atualizar.

use super::dependents::{drop_orphan_metadata, remove_column_dependents};
use super::*;

fn parse_endpoint(toks: &[SyntaxToken]) -> Option<(String, String, usize)> {
    if toks.len() >= 5 && toks[1].text() == "." && toks[3].text() == "." {
        let table = format!("{}.{}", unquote(toks[0].text()), unquote(toks[2].text()));
        let col = unquote(toks[4].text()).to_string();
        Some((table, col, 5))
    } else if toks.len() >= 3 && toks[1].text() == "." {
        let table = unquote(toks[0].text()).to_string();
        let col = unquote(toks[2].text()).to_string();
        Some((table, col, 3))
    } else {
        None
    }
}

/// Extrai os endpoints `(from_table, from_col, to_table, to_col)` de um nó `SyntaxKind::Ref`.
pub(super) fn parse_top_ref_endpoints(r: &SyntaxNode) -> Option<(String, String, String, String)> {
    let toks = sig(r);
    let colon = toks.iter().position(|t| t.text() == ":")?;
    let body = &toks[colon + 1..];
    let (from_t, from_c, mut k) = parse_endpoint(body)?;
    while k < body.len() && RefKind::is_op_token(body[k].text()) {
        k += 1;
    }
    let (to_t, to_c, _) = parse_endpoint(body.get(k..)?)?;
    Some((from_t, from_c, to_t, to_c))
}

/// `Ref: a.b > c.d` (muitos-para-um) no fim do texto.
#[must_use]
pub(crate) fn add_ref(text: &str, from: (&str, &str), to: (&str, &str)) -> String {
    let line = format!("Ref: {}.{} > {}.{}\n", from.0, from.1, to.0, to.1);
    let mut out = text.trim_end_matches('\n').to_string();
    out.push_str(if out.is_empty() { "" } else { "\n" });
    // junta com outras Refs se o texto já termina com uma; senão separa por linha em branco
    let last = out
        .lines()
        .last()
        .unwrap_or("")
        .trim_start()
        .to_ascii_lowercase();
    if !out.is_empty() && !last.starts_with("ref") {
        out.push('\n');
    }
    out.push_str(&line);
    out
}

/// Por que a relação criada arrastando de uma coluna foi recusada (#307).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// Origem e destino são a mesma tabela (o arraste não cria autorrelação).
    SameTable,
    /// A tabela não existe no documento.
    TableNotFound(String),
    /// A coluna não existe na tabela.
    ColumnNotFound {
        /// Tabela procurada.
        table: String,
        /// Coluna ausente.
        column: String,
    },
    /// Soltou fora de uma coluna e o destino não tem PK de uma coluna só.
    NoSinglePrimaryKey(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SameTable => write!(f, "a table cannot be linked to itself by dragging"),
            Self::TableNotFound(t) => write!(f, "table not found: {t}"),
            Self::ColumnNotFound { table, column } => {
                write!(f, "column not found: {table}.{column}")
            }
            Self::NoSinglePrimaryKey(t) => write!(
                f,
                "table '{t}' has no single-column primary key: drop on a column"
            ),
        }
    }
}

impl std::error::Error for LinkError {}

/// PK de uma coluna só (índice `[pk]` ou uma única coluna `[pk]`); composta ou ausente dá `None`.
fn single_pk(t: &schema::Table) -> Option<&str> {
    if let Some(ix) = t.indexes.iter().find(|ix| ix.pk) {
        return match ix.columns.as_slice() {
            [c] => c.column_name(),
            _ => None,
        };
    }
    let mut pks = t.columns.iter().filter(|c| c.pk);
    match (pks.next(), pks.next()) {
        (Some(c), None) => Some(&c.name),
        _ => None,
    }
}

/// `Ref: from.col > to.col` para a relação por arraste; sem coluna de destino usa a PK única.
/// Nunca cria coluna; uma Ref igual (em qualquer sentido, inline ou não) devolve o texto intacto.
pub(crate) fn link_columns(
    text: &str,
    from: (&str, &str),
    to: (&str, Option<&str>),
) -> Result<String, LinkError> {
    let model = dbml_analysis::analyze(text);
    let table = |name: &str| {
        model
            .table(name)
            .ok_or_else(|| LinkError::TableNotFound(name.to_string()))
    };
    let has_col = |t: &schema::Table, col: &str| {
        t.columns
            .iter()
            .chain(&t.hidden_columns)
            .any(|c| c.name == col)
    };
    let (ft, tt) = (table(from.0)?, table(to.0)?);
    if ft.qualified_name() == tt.qualified_name() {
        return Err(LinkError::SameTable);
    }
    let missing = |table: &str, column: &str| LinkError::ColumnNotFound {
        table: table.to_string(),
        column: column.to_string(),
    };
    if !has_col(ft, from.1) {
        return Err(missing(from.0, from.1));
    }
    let to_col = match to.1 {
        Some(c) if has_col(tt, c) => c,
        Some(c) => return Err(missing(to.0, c)),
        None => single_pk(tt).ok_or_else(|| LinkError::NoSinglePrimaryKey(to.0.to_string()))?,
    };
    let (fq, tq) = (ft.qualified_name(), tt.qualified_name());
    let same = |a: &schema::Endpoint, b: &schema::Endpoint| {
        a.qualified_table() == fq
            && a.cols() == [from.1]
            && b.qualified_table() == tq
            && b.cols() == [to_col]
    };
    if model
        .refs
        .iter()
        .any(|r| same(&r.from, &r.to) || same(&r.to, &r.from))
    {
        return Ok(text.to_string());
    }
    Ok(add_ref(text, from, (to.0, to_col)))
}

/// Linka `source_table` à `target_table` criando automaticamente a coluna `id_<source_table>`
/// (classificada como FK) em `target_table` e adicionando `Ref: target_table.id_<source_table> > source_table.<pk>`.
#[must_use]
pub(crate) fn link_tables(text: &str, source_table: &str, target_table: &str) -> String {
    if source_table == target_table {
        return text.to_string();
    }
    let root = parse(text).syntax();
    if find_table(&root, source_table).is_none() || find_table(&root, target_table).is_none() {
        return text.to_string();
    }
    let (pk_col, pk_ty) = primary_key_of(&root, source_table)
        .unwrap_or_else(|| ("id".to_string(), "int".to_string()));

    // Idempotência: se já existe Ref entre target_table e source_table.<pk_col>, não duplica
    for r in root.children().filter(|n| n.kind() == SyntaxKind::Ref) {
        if let Some((ft, _, tt, tc)) = parse_top_ref_endpoints(&r)
            && ft == target_table
            && tt == source_table
            && tc == pk_col
        {
            return text.to_string();
        }
    }

    let fk_base = format!("id_{}", bare_table_name(source_table));
    let fk_col = if find_table(&root, target_table)
        .and_then(|t| find_column(&t, &fk_base))
        .is_some()
    {
        // Se a coluna `id_<source_table>` já existe na tabela e não está ligada a outra Ref, reutiliza
        let used_in_other_ref = root
            .children()
            .filter(|n| n.kind() == SyntaxKind::Ref)
            .filter_map(|r| parse_top_ref_endpoints(&r))
            .any(|(ft, fc, tt, _)| ft == target_table && fc == fk_base && tt != source_table);
        if used_in_other_ref {
            unique_column_name(text, target_table, &fk_base)
        } else {
            fk_base
        }
    } else {
        fk_base
    };

    let with_col = if find_table(&root, target_table)
        .and_then(|t| find_column(&t, &fk_col))
        .is_some()
    {
        text.to_string()
    } else {
        add_column(text, target_table, &fk_col, &pk_ty).unwrap_or_else(|| text.to_string())
    };

    add_ref(&with_col, (target_table, &fk_col), (source_table, &pk_col))
}

/// Remove a linha `Ref:` entre `from` e `to` (ou inline) e apaga também a coluna FK `from.1` da tabela `from.0`.
#[must_use]
pub(crate) fn delete_ref(text: &str, from: (&str, &str), to: (&str, &str)) -> String {
    let original = text;
    let cleaned = if deletes_fk_column(text, from) {
        remove_column_dependents(text, from.0, from.1)
    } else {
        text.to_string()
    };
    let text = cleaned.as_str();
    let root = parse(text).syntax();
    let mut edits = Vec::new();

    for r in root.children().filter(|n| n.kind() == SyntaxKind::Ref) {
        if let Some((ft, fc, tt, tc)) = parse_top_ref_endpoints(&r)
            && ((ft == from.0 && fc == from.1 && tt == to.0 && tc == to.1)
                || (ft == to.0 && fc == to.1 && tt == from.0 && tc == from.1))
        {
            let mut lr = line_of(
                text,
                usize::from(r.text_range().start())..usize::from(r.text_range().end()),
            );
            if text[..lr.start].ends_with("\n\n") && lr.end == text.len() {
                lr.start -= 1;
            }
            edits.push((lr, String::new()));
        }
    }

    // Apaga também a coluna FK (`from.1` em `from.0`), conforme regra de negócio
    if deletes_fk_column(text, from)
        && let Some(c) = find_table(&root, from.0).and_then(|t| find_column(&t, from.1))
    {
        edits.push((
            line_of(
                text,
                usize::from(c.text_range().start())..usize::from(c.text_range().end()),
            ),
            String::new(),
        ));
    }

    let out = drop_orphan_metadata(original, &apply(text, edits));
    out.trim_end().to_string() + "\n"
}

/// `false` se a coluna não é local ou é a única `id [pk]` da tabela, que é preservada.
fn deletes_fk_column(text: &str, (table, column): (&str, &str)) -> bool {
    let root = parse(text).syntax();
    let Some(t) = find_table(&root, table) else {
        return false;
    };
    let Some(c) = find_column(&t, column) else {
        return false;
    };
    let is_sole_id_pk = column == "id"
        && column_names(&t).len() == 1
        && sig(&c).iter().any(|k| k.text().eq_ignore_ascii_case("pk"));
    !is_sole_id_pk
}

/// Desired cardinality and referential actions for [`update_ref`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefUpdate {
    /// Target cardinality operator (`>`, `<`, `-`, `<>`).
    pub kind: RefKind,
    /// Desired `ON DELETE` action (`None` clears `delete:`).
    pub on_delete: Option<RefAction>,
    /// Desired `ON UPDATE` action (`None` clears `update:`).
    pub on_update: Option<RefAction>,
}

fn format_actions_parts(on_delete: Option<RefAction>, on_update: Option<RefAction>) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(d) = on_delete {
        parts.push(format!("delete: {}", d.as_dbml_str()));
    }
    if let Some(u) = on_update {
        parts.push(format!("update: {}", u.as_dbml_str()));
    }
    parts
}

fn rewrite_bracket_actions(
    text: &str,
    toks: &[SyntaxToken],
    open_idx: usize,
    close_idx: usize,
    on_delete: Option<RefAction>,
    on_update: Option<RefAction>,
) -> String {
    let inner = &toks[open_idx + 1..close_idx];
    let mut kept: Vec<String> = Vec::new();
    for part in inner.split(|t| t.kind() == SyntaxKind::Comma) {
        let Some(first) = part.first() else { continue };
        let kw = first.text().to_ascii_lowercase();
        if matches!(kw.as_str(), "delete" | "update") {
            continue;
        }
        let Some(last) = part.last() else { continue };
        let start = usize::from(first.text_range().start());
        let end = usize::from(last.text_range().end());
        kept.push(text[start..end].to_string());
    }
    kept.extend(format_actions_parts(on_delete, on_update));
    if kept.is_empty() {
        String::new()
    } else {
        format!("[{}]", kept.join(", "))
    }
}

/// Edições de cardinalidade/ações nos `Ref:` de topo que ligam `from` ↔ `to` (em qualquer sentido).
fn top_level_ref_edits(
    text: &str,
    root: &SyntaxNode,
    from: (&str, &str),
    to: (&str, &str),
    update: RefUpdate,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    for r in root.children().filter(|n| n.kind() == SyntaxKind::Ref) {
        let toks = sig(&r);
        let Some(colon) = toks.iter().position(|t| t.text() == ":") else {
            continue;
        };
        let body = &toks[colon + 1..];
        let Some(op_idx) = (3..body.len()).find(|&k| !RefKind::is_op_token(body[k].text())) else {
            continue;
        };
        if op_idx == 3
            || body.get(1).is_none_or(|t| t.text() != ".")
            || body.get(op_idx + 1).is_none_or(|t| t.text() != ".")
            || body.get(op_idx + 2).is_none()
        {
            continue;
        }
        let (ft, fc) = (unquote(body[0].text()), unquote(body[2].text()));
        let (tt, tc) = (
            unquote(body[op_idx].text()),
            unquote(body[op_idx + 2].text()),
        );
        let forward = ft == from.0 && fc == from.1 && tt == to.0 && tc == to.1;
        let reverse = ft == to.0 && fc == to.1 && tt == from.0 && tc == from.1;
        if !forward && !reverse {
            continue;
        }
        let effective_kind = if reverse {
            match update.kind {
                RefKind::ManyToOne => RefKind::OneToMany,
                RefKind::OneToMany => RefKind::ManyToOne,
                other => other,
            }
        } else {
            update.kind
        };
        let op_start = usize::from(body[3].text_range().start());
        let op_end = usize::from(body[op_idx - 1].text_range().end());
        edits.push((op_start..op_end, effective_kind.as_dbml_op().to_string()));

        let after = op_idx + 3;
        if let Some(open_rel) = body[after..]
            .iter()
            .position(|t| t.kind() == SyntaxKind::LBracket)
            && let Some(close_rel) = body[after + open_rel..]
                .iter()
                .position(|t| t.kind() == SyntaxKind::RBracket)
        {
            let open_i = after + open_rel;
            let close_i = open_i + close_rel;
            let rewritten = rewrite_bracket_actions(
                text,
                body,
                open_i,
                close_i,
                update.on_delete,
                update.on_update,
            );
            let mut b_start = usize::from(body[open_i].text_range().start());
            if rewritten.is_empty() && text[..b_start].ends_with(' ') {
                b_start -= 1;
            }
            let b_end = usize::from(body[close_i].text_range().end());
            edits.push((b_start..b_end, rewritten));
        } else {
            let parts = format_actions_parts(update.on_delete, update.on_update);
            if !parts.is_empty() {
                let insert_at = usize::from(body[op_idx + 2].text_range().end());
                edits.push((insert_at..insert_at, format!(" [{}]", parts.join(", "))));
            }
        }
    }
}

/// Edições no `[ref: ...]` inline da coluna `from` que aponta para `to`.
fn inline_ref_edits(
    text: &str,
    root: &SyntaxNode,
    from: (&str, &str),
    to: (&str, &str),
    update: RefUpdate,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    if let Some(t) = find_table(root, from.0)
        && let Some(c) = find_column(&t, from.1)
    {
        let toks = sig(&c);
        if let Some(open_i) = toks.iter().position(|k| k.kind() == SyntaxKind::LBracket)
            && let Some(close_rel) = toks[open_i..]
                .iter()
                .position(|k| k.kind() == SyntaxKind::RBracket)
        {
            let close_i = open_i + close_rel;
            let inner = &toks[open_i + 1..close_i];
            let mut matches_inline_ref = false;
            for part in inner.split(|k| k.kind() == SyntaxKind::Comma) {
                if part
                    .first()
                    .is_some_and(|k| k.text().eq_ignore_ascii_case("ref"))
                    && part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon)
                {
                    let mut op_start_i = 2;
                    while op_start_i < part.len() && RefKind::is_op_token(part[op_start_i].text()) {
                        op_start_i += 1;
                    }
                    if op_start_i > 2
                        && part.get(op_start_i + 1).is_some_and(|k| k.text() == ".")
                        && part.get(op_start_i + 2).is_some()
                        && unquote(part[op_start_i].text()) == to.0
                        && unquote(part[op_start_i + 2].text()) == to.1
                    {
                        matches_inline_ref = true;
                        let op_s = usize::from(part[2].text_range().start());
                        let op_e = usize::from(part[op_start_i - 1].text_range().end());
                        edits.push((op_s..op_e, update.kind.as_dbml_op().to_string()));
                    }
                }
            }
            if matches_inline_ref {
                // Reconstruct the bracket using the updated operator slice if actions changed
                let mut has_action_tokens = false;
                for part in inner.split(|k| k.kind() == SyntaxKind::Comma) {
                    if let Some(first) = part.first()
                        && (first.text().eq_ignore_ascii_case("delete")
                            || first.text().eq_ignore_ascii_case("update"))
                    {
                        has_action_tokens = true;
                        break;
                    }
                }
                if has_action_tokens || update.on_delete.is_some() || update.on_update.is_some() {
                    // Apply operator edit first on a local string if needed, or replace the whole bracket cleanly
                    let b_start = usize::from(toks[open_i].text_range().start());
                    let b_end = usize::from(toks[close_i].text_range().end());
                    let mut kept: Vec<String> = Vec::new();
                    for part in inner.split(|k| k.kind() == SyntaxKind::Comma) {
                        let Some(first) = part.first() else { continue };
                        let kw = first.text().to_ascii_lowercase();
                        if matches!(kw.as_str(), "delete" | "update") {
                            continue;
                        }
                        if kw == "ref" && part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon)
                        {
                            kept.push(format!(
                                "ref: {} {}.{}",
                                update.kind.as_dbml_op(),
                                to.0,
                                to.1
                            ));
                        } else if let Some(last) = part.last() {
                            let s = usize::from(first.text_range().start());
                            let e = usize::from(last.text_range().end());
                            kept.push(text[s..e].to_string());
                        }
                    }
                    kept.extend(format_actions_parts(update.on_delete, update.on_update));
                    // Remove the earlier operator-only edit inside this bracket to avoid overlapping ranges
                    edits.retain(|(r, _)| r.start < b_start || r.end > b_end);
                    edits.push((b_start..b_end, format!("[{}]", kept.join(", "))));
                }
            }
        }
    }
}

/// Updates cardinality and `delete:` / `update:` actions on an existing top-level or inline `Ref`.
#[must_use]
pub(crate) fn update_ref(
    text: &str,
    from: (&str, &str),
    to: (&str, &str),
    update: RefUpdate,
) -> String {
    let root = parse(text).syntax();
    let mut edits = Vec::new();

    top_level_ref_edits(text, &root, from, to, update, &mut edits);
    inline_ref_edits(text, &root, from, to, update, &mut edits);

    if edits.is_empty() {
        return text.to_string();
    }
    apply(text, edits)
}
