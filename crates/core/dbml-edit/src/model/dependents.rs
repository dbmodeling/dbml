//! Declarações do DBML 2025–2026 que citam tabelas e colunas (`Records`, `Metadata`, `Dep`):
//! acompanham renomeações e somem junto com o alvo, para o documento continuar válido.

use super::*;
use crate::records::find_records_block;
use std::collections::BTreeSet;

type Edit = (Range<usize>, String);

const KIND_TABLE: &str = "table";
const KIND_COLUMN: &str = "column";
const KIND_REF: &str = "ref";
const KIND_DEP: &str = "dep";

fn node_range(n: &SyntaxNode) -> Range<usize> {
    usize::from(n.text_range().start())..usize::from(n.text_range().end())
}

fn is_name(t: &SyntaxToken) -> bool {
    matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str)
}

/// Tokens significativos do cabeçalho do nó, até o `{` (exclusive).
pub(crate) fn header_tokens(n: &SyntaxNode) -> Vec<SyntaxToken> {
    n.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| !k.kind().is_trivia())
        .take_while(|k| k.kind() != SyntaxKind::LBrace)
        .collect()
}

/// Intervalo do bloco com a linha em branco que o separa do anterior.
pub(crate) fn block_range(text: &str, n: &SyntaxNode) -> Range<usize> {
    let mut r = line_of(text, node_range(n));
    if text[..r.start].ends_with("\n\n") {
        r.start -= 1;
    }
    r
}

/// `true` quando `[schema.]nome` cita a tabela `t` pelo nome (não pelo alias).
fn names_table(root: &SyntaxNode, t: &SyntaxNode, cited: &str) -> bool {
    find_table(root, cited).as_ref() == Some(t)
        || cited
            .strip_prefix("public.")
            .is_some_and(|bare| find_table(root, bare).as_ref() == Some(t))
}

fn table_alias(t: &SyntaxNode) -> Option<String> {
    let head = header_tokens(t);
    let at = head
        .iter()
        .position(|k| k.kind() == SyntaxKind::Ident && k.text().eq_ignore_ascii_case("as"))?;
    head.get(at + 1).map(|k| unquote(k.text()).to_string())
}

/// Nome citado por uma sequência `a`, `a.b` ou `a.b.c`, com o intervalo da parte da tabela.
struct Citation {
    table: String,
    table_range: Range<usize>,
    column: Option<String>,
}

impl Citation {
    /// Interpreta um endpoint. `a.b` é `schema.tabela` só quando essa tabela existe e `a` não é tabela.
    fn parse(root: &SyntaxNode, toks: &[SyntaxToken]) -> Option<Self> {
        let names: Vec<&SyntaxToken> = toks.iter().filter(|t| is_name(t)).collect();
        let text = |i: usize| unquote(names[i].text());
        let table_len = match names.len() {
            1 => 1,
            2 => {
                let qualified = format!("{}.{}", text(0), text(1));
                let is_schema =
                    find_table(root, &qualified).is_some() && find_table(root, text(0)).is_none();
                if is_schema { 2 } else { 1 }
            }
            3 => 2,
            _ => return None,
        };
        Some(Self {
            table: (0..table_len).map(text).collect::<Vec<_>>().join("."),
            table_range: range(names[0]).start..range(names[table_len - 1]).end,
            column: (names.len() > table_len).then(|| text(names.len() - 1).to_string()),
        })
    }

    /// Cita `t` (por nome ou alias) e, se `column` foi pedida, essa coluna.
    fn hits(&self, root: &SyntaxNode, t: &SyntaxNode, column: Option<&str>) -> bool {
        let same_table = names_table(root, t, &self.table)
            || table_alias(t).as_deref() == Some(self.table.as_str());
        same_table && (column.is_none() || self.column.as_deref() == column)
    }
}

/// Endpoints de uma aresta `a -> b` / `a <- b`.
fn edge_citations(root: &SyntaxNode, toks: &[SyntaxToken]) -> Vec<Citation> {
    let end = toks
        .iter()
        .position(|t| t.kind() == SyntaxKind::LBracket)
        .unwrap_or(toks.len());
    toks[..end]
        .split(|t| t.kind() == SyntaxKind::Arrow)
        .filter_map(|side| Citation::parse(root, side))
        .collect()
}

/// Tokens da aresta de um `Dep: a -> b` curto (sem o prefixo `Dep:`).
fn short_dep_edge(dep: &SyntaxNode) -> Option<Vec<SyntaxToken>> {
    let toks = sig(dep);
    let colon = toks.iter().position(|t| t.kind() == SyntaxKind::Colon)?;
    Some(toks[colon + 1..].to_vec())
}

fn children_of(n: &SyntaxNode, kind: SyntaxKind) -> impl Iterator<Item = SyntaxNode> {
    n.children().filter(move |c| c.kind() == kind)
}

/// Configurações de um `[...]`, uma por elemento, com os tokens dos colchetes.
pub(crate) struct Settings {
    pub(crate) open: SyntaxToken,
    pub(crate) close: SyntaxToken,
    pub(crate) parts: Vec<Vec<SyntaxToken>>,
}

pub(crate) fn settings(toks: &[SyntaxToken]) -> Option<Settings> {
    let open = toks.iter().position(|t| t.kind() == SyntaxKind::LBracket)?;
    let close = open
        + toks[open..]
            .iter()
            .position(|t| t.kind() == SyntaxKind::RBracket)?;
    Some(Settings {
        open: toks[open].clone(),
        close: toks[close].clone(),
        parts: toks[open + 1..close]
            .split(|t| t.kind() == SyntaxKind::Comma)
            .filter(|p| !p.is_empty())
            .map(<[SyntaxToken]>::to_vec)
            .collect(),
    })
}

fn part_text<'a>(text: &'a str, part: &[SyntaxToken]) -> &'a str {
    match (part.first(), part.last()) {
        (Some(a), Some(b)) => &text[range(a).start..range(b).end],
        _ => "",
    }
}

pub(crate) fn setting_is(part: &[SyntaxToken], key: &str) -> bool {
    part.first()
        .is_some_and(|k| unquote(k.text()).eq_ignore_ascii_case(key))
}

/// Citação de uma configuração inline `dep: <- x`.
fn inline_dep(root: &SyntaxNode, part: &[SyntaxToken]) -> Option<Citation> {
    if !setting_is(part, KIND_DEP) {
        return None;
    }
    let arrow = part.iter().position(|t| t.kind() == SyntaxKind::Arrow)?;
    Citation::parse(root, &part[arrow + 1..])
}

/// `[...]` do cabeçalho e de cada coluna de todas as tabelas e partials.
fn all_settings(root: &SyntaxNode) -> Vec<Settings> {
    let mut out = Vec::new();
    for t in root
        .children()
        .filter(|n| matches!(n.kind(), SyntaxKind::Table | SyntaxKind::TablePartial))
    {
        out.extend(settings(&header_tokens(&t)));
        out.extend(children_of(&t, SyntaxKind::Column).filter_map(|c| settings(&sig(&c))));
    }
    out
}

/// `(tipo em minúsculas, tokens do alvo)` de um bloco `Metadata <Tipo> <alvo>`.
fn metadata_target(meta: &SyntaxNode) -> Option<(String, Vec<SyntaxToken>)> {
    let head = header_tokens(meta);
    let kind = head.get(1)?.text().to_ascii_lowercase();
    let end = head
        .iter()
        .position(|t| t.kind() == SyntaxKind::LBracket)
        .unwrap_or(head.len());
    Some((kind, head.get(2..end)?.to_vec()))
}

fn joined(toks: &[SyntaxToken]) -> String {
    toks.iter().map(|t| unquote(t.text())).collect()
}

/// `true` se o bloco `Metadata` descreve `t` (ou, com `column`, essa coluna de `t`).
fn metadata_hits(
    root: &SyntaxNode,
    meta: &SyntaxNode,
    t: &SyntaxNode,
    column: Option<&str>,
) -> bool {
    let Some((kind, target)) = metadata_target(meta) else {
        return false;
    };
    let target = joined(&target);
    match kind.as_str() {
        KIND_TABLE => column.is_none() && names_table(root, t, &target),
        KIND_COLUMN => target.rsplit_once('.').is_some_and(|(tbl, col)| {
            names_table(root, t, tbl) && column.is_none_or(|wanted| wanted == col)
        }),
        _ => false,
    }
}

/// Edições que trocam o nome da tabela `t` por `new` onde ela é citada sem coluna
/// (`tabela.coluna` já é tratado por `rename_table`). Citações por alias ficam como estão.
pub(super) fn rename_table_edits(root: &SyntaxNode, t: &SyntaxNode, new: &str) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut cite = |c: Option<Citation>| {
        if let Some(c) = c.filter(|c| c.column.is_none() && names_table(root, t, &c.table)) {
            edits.push((c.table_range, new.to_string()));
        }
    };
    for rec in children_of(root, SyntaxKind::Records) {
        let head = header_tokens(&rec);
        let end = head
            .iter()
            .position(|k| matches!(k.kind(), SyntaxKind::LParen | SyntaxKind::LBracket))
            .unwrap_or(head.len());
        cite(head.get(1..end).and_then(|h| Citation::parse(root, h)));
    }
    for meta in children_of(root, SyntaxKind::Metadata) {
        if let Some((kind, target)) = metadata_target(&meta)
            && kind == KIND_TABLE
        {
            let names: Vec<_> = target.iter().filter(|k| is_name(k)).collect();
            if let (Some(first), Some(last)) = (names.first(), names.last()) {
                cite(Some(Citation {
                    table: joined(&target),
                    table_range: range(first).start..range(last).end,
                    column: None,
                }));
            }
        }
    }
    for dep in children_of(root, SyntaxKind::Dep) {
        let edges = children_of(&dep, SyntaxKind::DepEdge).map(|e| sig(&e));
        for edge in edges.chain(short_dep_edge(&dep)) {
            for c in edge_citations(root, &edge) {
                cite(Some(c));
            }
        }
    }
    for s in all_settings(root) {
        s.parts.iter().for_each(|p| cite(inline_dep(root, p)));
    }
    edits
}

/// Tokens de coluna do cabeçalho `(a, b)` de um bloco `Records`; `None` se a lista é implícita.
pub(crate) fn records_header_columns(rec: &SyntaxNode) -> Option<Vec<SyntaxToken>> {
    let head = header_tokens(rec);
    let open = head.iter().position(|k| k.kind() == SyntaxKind::LParen)?;
    let close = head.iter().rposition(|k| k.kind() == SyntaxKind::RParen)?;
    Some(
        head.get(open + 1..close)?
            .iter()
            .filter(|k| is_name(k))
            .cloned()
            .collect(),
    )
}

/// Edição do nome da coluna no cabeçalho do `Records` de `table`.
pub(super) fn rename_records_column(
    root: &SyntaxNode,
    table: &str,
    old: &str,
    new: &str,
) -> Option<Edit> {
    let header = records_header_columns(&find_records_block(root, table)?)?;
    let tok = header.iter().find(|k| unquote(k.text()) == old)?;
    Some((range(tok), new.to_string()))
}

/// Colunas de `t` na ordem do modelo resolvido, com o partial de origem das herdadas:
/// a coluna local vence, depois o último partial injetado.
pub(crate) fn effective_columns(
    root: &SyntaxNode,
    t: &SyntaxNode,
) -> Vec<(String, Option<String>)> {
    let local: BTreeSet<String> = column_names(t).into_iter().collect();
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for child in t.children() {
        match child.kind() {
            SyntaxKind::Column => {
                if let Some(name) = sig(&child).first() {
                    out.push((unquote(name.text()).to_string(), None));
                }
            }
            SyntaxKind::Injection => {
                let Some(pname) = injection_name(&child) else {
                    continue;
                };
                let Some(partial) = find_table_partial(root, &pname) else {
                    continue;
                };
                for col in column_names(&partial) {
                    let wins = !local.contains(&col)
                        && find_effective_column(root, t, &col)
                            .is_some_and(|(_, origin)| origin.as_deref() == Some(pname.as_str()));
                    if wins {
                        out.push((col, Some(pname.clone())));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Remove o `index`-ésimo item de uma lista separada por vírgulas (que pode ter itens vazios).
pub(crate) fn remove_list_item(toks: &[SyntaxToken], index: usize) -> Option<Range<usize>> {
    let commas: Vec<&SyntaxToken> = toks
        .iter()
        .filter(|t| t.kind() == SyntaxKind::Comma)
        .collect();
    if index > commas.len() || commas.is_empty() {
        return None;
    }
    let last_end = range(toks.last()?).end;
    if index > 0 {
        let end = commas.get(index).map_or(last_end, |c| range(c).start);
        return Some(range(commas[index - 1]).start..end);
    }
    let after = range(commas[0]).end;
    let next = toks.iter().find(|t| range(t).start >= after);
    Some(range(toks.first()?).start..next.map_or(after, |t| range(t).start))
}

/// Remove `col` do `Records` de `t`: o nome no cabeçalho e o valor de cada linha.
fn remove_records_column(text: &str, root: &SyntaxNode, t: &SyntaxNode, col: &str) -> Vec<Edit> {
    let Some(rec) = table_qualified_name(t).and_then(|q| find_records_block(root, &q)) else {
        return Vec::new();
    };
    let explicit = records_header_columns(&rec);
    let columns: Vec<String> = match &explicit {
        Some(toks) => toks.iter().map(|k| unquote(k.text()).to_string()).collect(),
        None => effective_columns(root, t)
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    };
    let Some(index) = columns.iter().position(|c| c == col) else {
        return Vec::new();
    };
    if columns.len() == 1 {
        return vec![(block_range(text, &rec), String::new())];
    }
    let mut edits = Vec::new();
    if explicit.is_some() {
        let head = header_tokens(&rec);
        let open = head.iter().position(|k| k.kind() == SyntaxKind::LParen);
        let close = head.iter().rposition(|k| k.kind() == SyntaxKind::RParen);
        if let (Some(o), Some(c)) = (open, close) {
            edits.extend(remove_list_item(&head[o + 1..c], index));
        }
    }
    for row in children_of(&rec, SyntaxKind::RecordRow) {
        edits.extend(remove_list_item(&sig(&row), index));
    }
    edits.into_iter().map(|r| (r, String::new())).collect()
}

/// Remove `Metadata` e `Dep` que citam `t` (ou só a coluna `column` de `t`).
fn remove_citations(
    text: &str,
    root: &SyntaxNode,
    t: &SyntaxNode,
    column: Option<&str>,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    for meta in children_of(root, SyntaxKind::Metadata) {
        if metadata_hits(root, &meta, t, column) {
            edits.push((block_range(text, &meta), String::new()));
        }
    }
    let hits = |toks: &[SyntaxToken]| {
        edge_citations(root, toks)
            .iter()
            .any(|c| c.hits(root, t, column))
    };
    for dep in children_of(root, SyntaxKind::Dep) {
        if let Some(edge) = short_dep_edge(&dep).filter(|_| !is_block(&dep)) {
            if hits(&edge) {
                edits.push((line_of(text, node_range(&dep)), String::new()));
            }
            continue;
        }
        let edges: Vec<SyntaxNode> = children_of(&dep, SyntaxKind::DepEdge).collect();
        let dead: Vec<&SyntaxNode> = edges.iter().filter(|e| hits(&sig(e))).collect();
        if !dead.is_empty() && dead.len() == edges.len() {
            edits.push((block_range(text, &dep), String::new()));
        } else {
            edits.extend(
                dead.into_iter()
                    .map(|e| (line_of(text, node_range(e)), String::new())),
            );
        }
    }
    for s in all_settings(root) {
        let dead =
            |p: &Vec<SyntaxToken>| inline_dep(root, p).is_some_and(|c| c.hits(root, t, column));
        if !s.parts.iter().any(dead) {
            continue;
        }
        let kept: Vec<&str> = s
            .parts
            .iter()
            .filter(|p| !dead(p))
            .map(|p| part_text(text, p))
            .collect();
        let (open, close) = (range(&s.open), range(&s.close));
        edits.push(if kept.is_empty() {
            (
                text[..open.start].trim_end().len()..close.end,
                String::new(),
            )
        } else {
            (open.end..close.start, kept.join(", "))
        });
    }
    edits
}

fn is_block(n: &SyntaxNode) -> bool {
    n.children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::LBrace)
}

/// Remove tudo que depende da coluna `table.col`, sem tocar na coluna em si.
pub(super) fn remove_column_dependents(text: &str, table: &str, col: &str) -> String {
    let root = parse(text).syntax();
    let Some(t) = find_table(&root, table) else {
        return text.to_string();
    };
    let mut edits = remove_records_column(text, &root, &t, col);
    edits.extend(remove_citations(text, &root, &t, Some(col)));
    apply(text, edits)
}

/// Remove tudo que depende da tabela `table`, sem tocar na tabela em si.
pub(super) fn remove_table_dependents(text: &str, table: &str) -> String {
    let root = parse(text).syntax();
    let Some(t) = find_table(&root, table) else {
        return text.to_string();
    };
    let mut edits = remove_citations(text, &root, &t, None);
    edits.extend(
        table_qualified_name(&t)
            .and_then(|q| find_records_block(&root, &q))
            // O bloco aninhado sai junto com a tabela.
            .filter(|rec| rec.parent().as_ref() == Some(&root))
            .map(|rec| (block_range(text, &rec), String::new())),
    );
    apply(text, edits)
}

/// Nomes dos `Ref nome` e `Dep nome` de topo, como `(tipo, nome)`.
fn named_declarations(root: &SyntaxNode) -> BTreeSet<(&'static str, String)> {
    root.children()
        .filter_map(|n| {
            let kind = match n.kind() {
                SyntaxKind::Ref => KIND_REF,
                SyntaxKind::Dep => KIND_DEP,
                _ => return None,
            };
            let name = sig(&n).get(1).filter(|k| is_name(k)).cloned()?;
            Some((kind, unquote(name.text()).to_string()))
        })
        .collect()
}

/// Remove os `Metadata Ref`/`Metadata Dep` cujo alvo existia em `before` e sumiu em `after`.
pub(super) fn drop_orphan_metadata(before: &str, after: &str) -> String {
    let root = parse(after).syntax();
    let kept = named_declarations(&root);
    let gone: BTreeSet<_> = named_declarations(&parse(before).syntax())
        .difference(&kept)
        .cloned()
        .collect();
    let edits = children_of(&root, SyntaxKind::Metadata)
        .filter(|meta| {
            metadata_target(meta).is_some_and(|(kind, target)| {
                let target = joined(&target);
                gone.iter().any(|(k, name)| *k == kind && *name == target)
            })
        })
        .map(|meta| (block_range(after, &meta), String::new()))
        .collect();
    apply(after, edits)
}

/// Troca `~partial` em `t` pelo conteúdo do partial, sem a coluna `hidden`. Preserva em `t` o que
/// o partial fornecia: colunas que venciam a resolução, índices, checks, nota e cor.
pub(super) fn expand_injection(
    text: &str,
    root: &SyntaxNode,
    t: &SyntaxNode,
    partial: &str,
    hidden: &str,
) -> Option<String> {
    let injection = children_of(t, SyntaxKind::Injection)
        .filter(|n| injection_name(n).as_deref() == Some(partial))
        .last()?;
    let pnode = find_table_partial(root, partial)?;
    let at = line_of(text, node_range(&injection));
    let indent: String = text[at.start..]
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .collect();

    let from_partial: BTreeSet<String> = effective_columns(root, t)
        .into_iter()
        .filter(|(_, origin)| origin.as_deref() == Some(partial))
        .map(|(name, _)| name)
        .collect();
    // Nota e cor vêm da tabela ou, na falta, do último partial que as define.
    let provides = |key: &str| {
        let later = children_of(t, SyntaxKind::Injection)
            .skip_while(|n| n != &injection)
            .skip(1)
            .filter_map(|n| find_table_partial(root, &injection_name(&n)?));
        !std::iter::once(t.clone())
            .chain(later)
            .any(|n| defines(&n, key))
    };
    let keep_note = provides(SETTING_NOTE);
    let keep_color = provides(SETTING_COLOR);

    let mut body: Vec<String> = Vec::new();
    for child in pnode.children() {
        let source = child.text().to_string();
        match child.kind() {
            SyntaxKind::Column => {
                let name = sig(&child).first().map(|k| unquote(k.text()).to_string())?;
                if name != hidden && from_partial.contains(&name) {
                    body.push(source.trim().to_string());
                }
            }
            SyntaxKind::Indexes | SyntaxKind::Block => {
                body.extend(block_without_column(&child, hidden));
            }
            SyntaxKind::Note if keep_note => body.push(source.trim().to_string()),
            _ => {}
        }
    }
    let mut replacement = String::new();
    for item in &body {
        replacement.push_str(&indent);
        replacement.push_str(item);
        replacement.push('\n');
    }
    let mut edits = vec![(at, replacement)];

    let inherited: Vec<String> = settings(&header_tokens(&pnode))
        .iter()
        .flat_map(|s| &s.parts)
        .filter(|p| {
            (keep_note && setting_is(p, SETTING_NOTE))
                || (keep_color && setting_is(p, SETTING_COLOR))
        })
        .map(|p| part_text(text, p).to_string())
        .collect();
    if !inherited.is_empty() {
        let inherited = inherited.join(", ");
        edits.push(if let Some(s) = settings(&header_tokens(t)) {
            let end = range(&s.close).start;
            let sep = if s.parts.is_empty() { "" } else { ", " };
            (end..end, format!("{sep}{inherited}"))
        } else {
            let end = range(header_tokens(t).last()?).end;
            (end..end, format!(" [{inherited}]"))
        });
    }
    Some(apply(text, edits))
}

const SETTING_NOTE: &str = "note";
const SETTING_COLOR: &str = "headercolor";

/// `true` se o nó define a configuração no cabeçalho ou, para a nota, no corpo.
fn defines(n: &SyntaxNode, key: &str) -> bool {
    settings(&header_tokens(n)).is_some_and(|s| s.parts.iter().any(|p| setting_is(p, key)))
        || (key == SETTING_NOTE && children_of(n, SyntaxKind::Note).next().is_some())
}

/// Texto de um bloco `indexes`/`checks` sem as linhas que citam `column`; `None` se nada sobra.
fn block_without_column(block: &SyntaxNode, column: &str) -> Option<String> {
    let source = block.text().to_string();
    let toks = sig(block);
    let open = toks.iter().position(|k| k.kind() == SyntaxKind::LBrace)?;
    let close = toks.iter().rposition(|k| k.kind() == SyntaxKind::RBrace)?;
    let base = node_range(block).start;
    let mut dead: Vec<Range<usize>> = Vec::new();
    let mut alive = false;
    let mut depth_toks = toks[open + 1..close].iter().peekable();
    while let Some(first) = depth_toks.next() {
        let start = range(first).start - base;
        let line_end = source[start..]
            .find('\n')
            .map_or(source.len(), |i| start + i);
        let mut line = vec![first];
        while let Some(tok) = depth_toks.next_if(|k| range(k).start - base < line_end) {
            line.push(tok);
        }
        // As configurações (`[name: ...]`) não são referências a colunas.
        let cites = line
            .iter()
            .take_while(|k| k.kind() != SyntaxKind::LBracket)
            .any(|k| cites_column(k, column));
        if cites {
            let end = range(line.last()?).end - base;
            dead.push(line_of(&source, start..end));
        } else {
            alive = true;
        }
    }
    alive.then(|| {
        apply(
            &source,
            dead.into_iter().map(|r| (r, String::new())).collect(),
        )
    })
}

/// O token é a coluna, ou uma expressão entre crases que a menciona.
fn cites_column(tok: &SyntaxToken, column: &str) -> bool {
    if tok.text().starts_with('`') {
        unquote(tok.text())
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == column)
    } else {
        is_name(tok) && unquote(tok.text()) == column
    }
}
