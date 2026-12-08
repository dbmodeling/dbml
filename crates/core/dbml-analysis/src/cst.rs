//! CST navigation helpers shared by the schema projection and the linter.

use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as tokens, unquote};
use schema::Endpoint;

/// Tokens do cabeçalho (`Table nome [opções] {`), sem trivia.
pub(crate) fn header(node: &SyntaxNode) -> Vec<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia())
        .take_while(|t| t.kind() != SyntaxKind::LBrace)
        .collect()
}

/// Valor de `chave: valor` dentro de `[...]` (o valor pode vir em vários tokens, ex.: `#3498DB`).
pub(crate) fn setting(toks: &[SyntaxToken], key: &str) -> Option<String> {
    let i = toks
        .iter()
        .position(|t| t.text().eq_ignore_ascii_case(key))?;
    let rest = toks.get(i + 1..)?;
    let start = usize::from(rest.first().as_ref().is_some_and(|t| t.text() == ":"));
    let v: String = rest[start..]
        .iter()
        .take_while(|t| !matches!(t.kind(), SyntaxKind::Comma | SyntaxKind::RBracket))
        .map(rowan::SyntaxToken::text)
        .collect();
    (!v.is_empty()).then(|| unquote(&v).to_string())
}

/// Parses `[schema.]name [as alias]` from a `Table` or `Enum` header (tokens before `[`).
pub(crate) fn parse_qualified_header(
    head: &[SyntaxToken],
    kw: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let before_bracket: Vec<&SyntaxToken> = head
        .iter()
        .take_while(|t| t.kind() != SyntaxKind::LBracket)
        .collect();
    let start = usize::from(
        before_bracket
            .first()
            .is_some_and(|t| t.text().eq_ignore_ascii_case(kw)),
    );
    let toks = &before_bracket[start..];
    let (schema, name, rest_idx) = match toks {
        [s, dot, n, ..]
            if matches!(s.kind(), SyntaxKind::Ident | SyntaxKind::Str)
                && dot.text() == "."
                && matches!(n.kind(), SyntaxKind::Ident | SyntaxKind::Str) =>
        {
            (
                Some(unquote(s.text()).to_string()),
                Some(unquote(n.text()).to_string()),
                3,
            )
        }
        [n, ..] if matches!(n.kind(), SyntaxKind::Ident | SyntaxKind::Str) => {
            let raw = unquote(n.text());
            if let Some((s, t)) = raw.split_once('.') {
                (Some(s.to_string()), Some(t.to_string()), 1)
            } else {
                (None, Some(raw.to_string()), 1)
            }
        }
        _ => (None, None, 0),
    };
    let alias = match &toks[rest_idx..] {
        [as_kw, a, ..]
            if as_kw.text().eq_ignore_ascii_case("as")
                && matches!(a.kind(), SyntaxKind::Ident | SyntaxKind::Str) =>
        {
            Some(unquote(a.text()).to_string())
        }
        _ => None,
    };
    (schema, name, alias)
}

/// Parses `[schema.]table` from a `TableGroup` member item.
pub(crate) fn qualified_member(toks: &[SyntaxToken]) -> Option<String> {
    match toks {
        [s, dot, t, ..]
            if matches!(s.kind(), SyntaxKind::Ident | SyntaxKind::Str)
                && dot.text() == "."
                && matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str) =>
        {
            Some(format!("{}.{}", unquote(s.text()), unquote(t.text())))
        }
        [first, ..] if matches!(first.kind(), SyntaxKind::Ident | SyntaxKind::Str) => {
            Some(unquote(first.text()).to_string())
        }
        _ => None,
    }
}

/// Parses `[schema.]table.column` or `[schema.]table.(c1, c2, ...)` and returns `(Endpoint, consumed_tokens)`.
pub(crate) fn endpoint(toks: &[&str]) -> Option<(Endpoint, usize)> {
    let (schema, table, col_start) = match toks {
        [s, ".", t, ".", ..] => (Some(unquote(s).to_string()), unquote(t).to_string(), 4usize),
        [t, ".", ..] => {
            let raw = unquote(t);
            if let Some((s, tbl)) = raw.split_once('.') {
                (Some(s.to_string()), tbl.to_string(), 2usize)
            } else {
                (None, raw.to_string(), 2usize)
            }
        }
        _ => return None,
    };

    let rest = toks.get(col_start..)?;
    if rest.first().copied() == Some("(") {
        let close_rel = rest.iter().position(|t| *t == ")")?;
        let cols: Vec<String> = rest[1..close_rel]
            .iter()
            .copied()
            .filter(|t| *t != ",")
            .map(|t| unquote(t).to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let primary = cols.first()?.clone();
        Some((
            Endpoint {
                schema,
                table,
                column: primary,
                columns: cols,
            },
            col_start + close_rel + 1,
        ))
    } else {
        let col = unquote(rest.first()?).to_string();
        if col.is_empty() {
            return None;
        }
        Some((
            Endpoint {
                schema,
                table,
                column: col.clone(),
                columns: vec![col],
            },
            col_start + 1,
        ))
    }
}

/// Texto de um bloco `Note: '...'` ou `Note { '...' }`.
pub(crate) fn extract_note(node: &SyntaxNode) -> Option<String> {
    let toks = tokens(node);
    let val_tok = toks
        .iter()
        .find(|t| t.kind() == SyntaxKind::Str)
        .or_else(|| {
            toks.iter()
                .skip_while(|t| t.kind() != SyntaxKind::Colon)
                .nth(1)
        })?;
    let text = unquote(val_tok.text());
    (!text.is_empty()).then(|| text.to_string())
}
