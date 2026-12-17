//! Validação de referências: resolução de endpoints, semântica de FK e detecção de ciclos.

use super::settings::ColumnFlags;
use super::types::type_family;
use super::{Diagnostic, Severity, TableIndex, diag, range};
use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as sig_tokens, unquote};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// Grafo de FKs (filho → pais) e âncoras usadas no diagnóstico de ciclos.
#[derive(Default)]
struct FkGraph {
    edges: BTreeMap<String, BTreeSet<String>>,
    anchors: BTreeMap<(String, String), Range<usize>>,
}

/// 2ª passada: referências de topo e inline, seguidas da detecção de ciclos de FK.
pub(super) fn lint_refs(root: &SyntaxNode, idx: &TableIndex, out: &mut Vec<Diagnostic>) {
    let mut fk = FkGraph::default();
    for r in root.children().filter(|n| n.kind() == SyntaxKind::Ref) {
        lint_top_level_ref(&r, idx, &mut fk, out);
    }
    for t in root.children().filter(|n| n.kind() == SyntaxKind::Table) {
        lint_inline_refs(&t, idx, &mut fk, out);
    }
    detect_fk_cycles(&fk.edges, &fk.anchors, out);
}

/// `Ref: a.b > c.d` (inclusive compostas): endpoints, aridade, tipos e semântica de FK.
fn lint_top_level_ref(
    r: &SyntaxNode,
    idx: &TableIndex,
    fk: &mut FkGraph,
    out: &mut Vec<Diagnostic>,
) {
    let ts = sig_tokens(r);
    let Some(colon) = ts.iter().position(|k| k.text() == ":") else {
        out.push(diag(
            range(&ts[0]),
            Severity::Error,
            "Expected `Ref: table.column > table.column`",
        ));
        return;
    };
    let body = &ts[colon + 1..];
    let body_strs: Vec<&str> = body.iter().map(rowan::SyntaxToken::text).collect();
    let parsed_from = crate::cst::endpoint(&body_strs);
    let op_start = parsed_from.as_ref().map_or(0, |(_, len)| *len);
    let mut op_idx = op_start;
    while op_idx < body.len() && schema::RefKind::is_op_token(body[op_idx].text()) {
        op_idx += 1;
    }
    let has_op = parsed_from.is_some() && RefOp::from_tokens(&body[op_start..op_idx]).is_some();
    let parsed_to = if has_op {
        crate::cst::endpoint(&body_strs[op_idx..])
    } else {
        None
    };
    let (Some((from_ep, _)), Some((to_ep, _))) = (parsed_from, parsed_to) else {
        out.push(diag(
            range(&ts[0]),
            Severity::Error,
            "Incomplete relation: expected `Ref: table.column > table.column`",
        ));
        return;
    };

    let from_key = check_endpoint(&from_ep, &body[0], &idx.tables, &idx.aliases, out);
    let to_anchor = body.get(op_idx).unwrap_or(&ts[0]);
    let to_key = check_endpoint(&to_ep, to_anchor, &idx.tables, &idx.aliases, out);

    let (from_cols, to_cols) = (from_ep.cols(), to_ep.cols());
    if from_cols.len() != to_cols.len() {
        out.push(diag(
            range(&ts[0]),
            Severity::Error,
            format!(
                "Composite foreign key column count mismatch ({} vs {})",
                from_cols.len(),
                to_cols.len()
            ),
        ));
        return;
    }
    let (Some(ft), Some(tt)) = (from_key, to_key) else {
        return;
    };
    if ft == tt && from_cols == to_cols {
        out.push(diag(
            range(&body[0]),
            Severity::Error,
            format!(
                "A column cannot reference itself (`{ft}.{}`)",
                from_ep.primary_column()
            ),
        ));
        return;
    }
    if let Some(op) = RefOp::from_tokens(&body[op_start..op_idx]) {
        for (&fc, &tc) in from_cols.iter().zip(to_cols.iter()) {
            let rel = FkRelation {
                ft,
                fc,
                tt,
                tc,
                op,
                anchor_tok: &body[0],
                target_tok: &body[0],
            };
            check_fk_types(&rel, &idx.col_types, out);
        }
    }
    if from_cols.len() == 1
        && let Some(op) = RefOp::from_tokens(&body[op_start..op_idx])
        && let Some(target_tok) = body.get(op_idx + 2)
    {
        check_fk_semantics(
            &FkRelation {
                ft,
                fc: from_cols[0],
                tt,
                tc: to_cols[0],
                op,
                anchor_tok: &body[0],
                target_tok,
            },
            &idx.col_flags,
            &mut fk.edges,
            &mut fk.anchors,
            out,
        );
    }
}

/// Refs inline (`coluna tipo [ref: > t.c]`) de todas as colunas de uma tabela.
fn lint_inline_refs(t: &SyntaxNode, idx: &TableIndex, fk: &mut FkGraph, out: &mut Vec<Diagnostic>) {
    let t_head: Vec<_> = t
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .take_while(|k| k.kind() != SyntaxKind::LBrace)
        .collect();
    let (t_schema, t_name, _) = crate::cst::parse_qualified_header(&t_head, "table");
    let Some(ft_owned) = (match (&t_schema, &t_name) {
        (Some(s), Some(n)) => Some(format!("{s}.{n}")),
        (None, Some(n)) => Some(n.clone()),
        _ => None,
    }) else {
        return;
    };
    for c in t.children().filter(|n| n.kind() == SyntaxKind::Column) {
        lint_inline_ref(&ft_owned, &c, idx, fk, out);
    }
}

/// Ref inline de uma única coluna `c` da tabela `ft`.
fn lint_inline_ref(
    ft: &str,
    c: &SyntaxNode,
    idx: &TableIndex,
    fk: &mut FkGraph,
    out: &mut Vec<Diagnostic>,
) {
    let ts = sig_tokens(c);
    let Some(col_tok) = ts.first() else { return };
    let fc = unquote(col_tok.text());
    let Some(i) = ts.iter().position(|k| k.text().eq_ignore_ascii_case("ref")) else {
        return;
    };
    let tail: Vec<_> = ts[i + 1..]
        .iter()
        .take_while(|k| k.kind() != SyntaxKind::Comma && k.kind() != SyntaxKind::RBracket)
        .collect();
    if tail.first().is_none_or(|k| k.kind() != SyntaxKind::Colon) {
        return;
    }
    let body = &tail[1..];
    let mut op_end = 0;
    while op_end < body.len() && schema::RefKind::is_op_token(body[op_end].text()) {
        op_end += 1;
    }
    let body_strs: Vec<&str> = body[op_end..].iter().map(|k| k.text()).collect();
    if op_end == 0 {
        return;
    }
    let Some((to_ep, _)) = crate::cst::endpoint(&body_strs) else {
        return;
    };
    let anchor = body.get(op_end).copied().unwrap_or(&ts[i]);
    let Some(tt) = check_endpoint(&to_ep, anchor, &idx.tables, &idx.aliases, out) else {
        return;
    };
    let tc = to_ep.primary_column();
    if ft == tt && fc == tc {
        out.push(diag(
            range(&ts[i]),
            Severity::Error,
            format!("A column cannot reference itself (`{ft}.{fc}`)"),
        ));
    } else if let Some(op) = RefOp::from_token_refs(&body[..op_end]) {
        let target_tok = body.last().copied().unwrap_or(anchor);
        let rel = FkRelation {
            ft,
            fc,
            tt,
            tc,
            op,
            anchor_tok: &ts[i],
            target_tok,
        };
        check_fk_types(&rel, &idx.col_types, out);
        check_fk_semantics(&rel, &idx.col_flags, &mut fk.edges, &mut fk.anchors, out);
    }
}

pub(super) fn resolve_table_key<'a>(
    tables: &'a HashMap<String, HashSet<String>>,
    aliases: &'a HashMap<String, String>,
    schema: Option<&str>,
    table: &str,
) -> Option<&'a str> {
    if let Some(s) = schema {
        let qn = format!("{s}.{table}");
        if let Some((k, _)) = tables.get_key_value(&qn) {
            return Some(k.as_str());
        }
        if s == "public"
            && let Some((k, _)) = tables.get_key_value(table)
        {
            return Some(k.as_str());
        }
        return None;
    }
    if let Some(real) = aliases.get(table)
        && let Some((k, _)) = tables.get_key_value(real)
    {
        return Some(k.as_str());
    }
    if let Some((k, _)) = tables.get_key_value(table) {
        return Some(k.as_str());
    }
    let public_qn = format!("public.{table}");
    if let Some((k, _)) = tables.get_key_value(&public_qn) {
        return Some(k.as_str());
    }
    None
}

fn check_endpoint<'a>(
    ep: &schema::Endpoint,
    anchor: &SyntaxToken,
    tables: &'a HashMap<String, HashSet<String>>,
    aliases: &'a HashMap<String, String>,
    out: &mut Vec<Diagnostic>,
) -> Option<&'a str> {
    let key = resolve_table_key(tables, aliases, ep.schema.as_deref(), &ep.table);
    let Some(tkey) = key else {
        out.push(diag(
            range(anchor),
            Severity::Error,
            format!("Table `{}` does not exist", ep.qualified_table()),
        ));
        return None;
    };
    if let Some(cols) = tables.get(tkey) {
        for col in ep.cols() {
            if !cols.contains(col) {
                out.push(diag(
                    range(anchor),
                    Severity::Error,
                    format!("Column `{col}` does not exist in `{tkey}`"),
                ));
            }
        }
    }
    Some(tkey)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefOp {
    ManyToOne,
    OneToMany,
    OneToOne,
    ManyToMany,
}

impl RefOp {
    fn from_kind(kind: schema::RefKind) -> Self {
        match kind {
            schema::RefKind::ManyToOne => Self::ManyToOne,
            schema::RefKind::OneToMany => Self::OneToMany,
            schema::RefKind::OneToOne => Self::OneToOne,
            schema::RefKind::ManyToMany => Self::ManyToMany,
        }
    }

    fn from_tokens(toks: &[SyntaxToken]) -> Option<Self> {
        let op: String = toks.iter().map(SyntaxToken::text).collect();
        schema::RefKind::parse_dbml_op(&op).map(|(k, _, _)| Self::from_kind(k))
    }

    fn from_token_refs(toks: &[&SyntaxToken]) -> Option<Self> {
        let op: String = toks.iter().map(|t| t.text()).collect();
        schema::RefKind::parse_dbml_op(&op).map(|(k, _, _)| Self::from_kind(k))
    }
}

struct FkRelation<'a> {
    ft: &'a str,
    fc: &'a str,
    tt: &'a str,
    tc: &'a str,
    op: RefOp,
    anchor_tok: &'a SyntaxToken,
    target_tok: &'a SyntaxToken,
}

/// Avisa quando as pontas da FK são de famílias de tipo diferentes (inteiro x uuid x texto...).
/// Tamanhos diferentes dentro da mesma família (`int` x `bigint`) não contam.
fn check_fk_types(
    rel: &FkRelation<'_>,
    col_types: &HashMap<(String, String), String>,
    out: &mut Vec<Diagnostic>,
) {
    if rel.op == RefOp::ManyToMany {
        return;
    }
    let (child_t, child_c, parent_t, parent_c) = if rel.op == RefOp::OneToMany {
        (rel.tt, rel.tc, rel.ft, rel.fc)
    } else {
        (rel.ft, rel.fc, rel.tt, rel.tc)
    };
    let (Some(child_ty), Some(parent_ty)) = (
        col_types.get(&(child_t.to_string(), child_c.to_string())),
        col_types.get(&(parent_t.to_string(), parent_c.to_string())),
    ) else {
        return;
    };
    if let (Some(child_family), Some(parent_family)) =
        (type_family(child_ty), type_family(parent_ty))
        && child_family != parent_family
    {
        out.push(diag(
            range(rel.anchor_tok),
            Severity::Warning,
            format!(
                "FK `{child_t}.{child_c}` ({child_ty}) references `{parent_t}.{parent_c}` ({parent_ty}): types differ"
            ),
        ));
    }
}

fn check_fk_semantics(
    rel: &FkRelation<'_>,
    col_flags: &HashMap<(String, String), ColumnFlags>,
    fk_graph: &mut BTreeMap<String, BTreeSet<String>>,
    fk_anchors: &mut BTreeMap<(String, String), Range<usize>>,
    out: &mut Vec<Diagnostic>,
) {
    if rel.op == RefOp::ManyToMany {
        return;
    }
    let (child_t, child_c, parent_t, parent_c) = if rel.op == RefOp::OneToMany {
        (rel.tt, rel.tc, rel.ft, rel.fc)
    } else {
        (rel.ft, rel.fc, rel.tt, rel.tc)
    };

    let child_key = (child_t.to_string(), child_c.to_string());
    let parent_key = (parent_t.to_string(), parent_c.to_string());

    if let Some(parent_flags) = col_flags.get(&parent_key)
        && !parent_flags.is_unique_capable
    {
        out.push(diag(
            range(rel.target_tok),
            Severity::Warning,
            format!("Referenced column `{parent_t}.{parent_c}` is neither `pk` nor `unique`"),
        ));
    }

    if child_t == parent_t {
        if let Some(child_flags) = col_flags.get(&child_key)
            && child_flags.has_not_null
            && !child_flags.has_default
        {
            out.push(diag(
                range(rel.anchor_tok),
                Severity::Warning,
                format!(
                    "Self-referencing FK `{child_t}.{child_c}` is `not null` without a `default`, which prevents inserting the initial row"
                ),
            ));
        }
        return;
    }

    if col_flags.contains_key(&child_key) && col_flags.contains_key(&parent_key) {
        fk_graph
            .entry(child_key.0.clone())
            .or_default()
            .insert(parent_key.0.clone());
        fk_anchors
            .entry((child_key.0, parent_key.0))
            .or_insert_with(|| range(rel.anchor_tok));
    }
}

/// DFS iterativa (pilha explícita): a profundidade segue a cadeia de FKs e a pilha do Wasm é
/// pequena, então recursão proporcional ao schema abortaria o módulo.
pub(super) fn detect_fk_cycles(
    fk_graph: &BTreeMap<String, BTreeSet<String>>,
    fk_anchors: &BTreeMap<(String, String), Range<usize>>,
    out: &mut Vec<Diagnostic>,
) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Visiting,
        Visited,
    }

    static NO_NEIGHBORS: BTreeSet<String> = BTreeSet::new();
    let neighbors_of = |node: &str| fk_graph.get(node).unwrap_or(&NO_NEIGHBORS).iter();

    let mut state: HashMap<&str, State> = HashMap::new();
    let mut seen_cycles: HashSet<Vec<&str>> = HashSet::new();
    for root in fk_graph.keys() {
        if state.contains_key(root.as_str()) {
            continue;
        }
        state.insert(root, State::Visiting);
        let mut stack: Vec<&str> = vec![root];
        let mut iters = vec![neighbors_of(root)];
        while let Some(it) = iters.last_mut() {
            let node = stack[stack.len() - 1];
            let Some(next) = it.next() else {
                iters.pop();
                stack.pop();
                state.insert(node, State::Visited);
                continue;
            };
            match state.get(next.as_str()) {
                None => {
                    state.insert(next, State::Visiting);
                    stack.push(next);
                    iters.push(neighbors_of(next));
                }
                Some(State::Visiting) => {
                    let Some(pos) = stack.iter().position(|&n| n == next) else {
                        continue;
                    };
                    let cycle_nodes = &stack[pos..];
                    let min_pos = cycle_nodes
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| a.cmp(b))
                        .map_or(0, |(i, _)| i);
                    let canonical: Vec<&str> = cycle_nodes[min_pos..]
                        .iter()
                        .chain(cycle_nodes[..min_pos].iter())
                        .copied()
                        .collect();
                    if seen_cycles.insert(canonical) {
                        let mut path: Vec<&str> = cycle_nodes.to_vec();
                        path.push(next.as_str());
                        if let Some(anchor) = fk_anchors.get(&(node.to_string(), next.clone())) {
                            out.push(diag(
                                anchor.clone(),
                                Severity::Warning,
                                format!(
                                    "Circular foreign key dependency detected: {}",
                                    path.join(" -> ")
                                ),
                            ));
                        }
                    }
                }
                Some(State::Visited) => {}
            }
        }
    }
}
