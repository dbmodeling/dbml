//! Validação dos settings `[...]` de coluna e coleta de unicidade via `indexes`.

use super::{Diagnostic, Severity, diag, range};
use dbml_syntax::{SyntaxKind, SyntaxToken, descendant_tokens as sig_tokens, unquote};
use std::collections::HashMap;

#[derive(Default, Clone, Copy)]
pub(super) struct ColumnFlags {
    pub(super) is_unique_capable: bool,
    pub(super) has_not_null: bool,
    pub(super) has_default: bool,
}

/// Valores declarados do enum que tipa uma coluna, para validar o `default:` dela.
#[derive(Clone, Copy)]
pub(super) struct EnumContext<'a> {
    /// Nome do enum como escrito na coluna.
    pub(super) name: &'a str,
    pub(super) values: &'a [String],
}

/// Se o literal de string `text` ficou sem a aspa de fechamento (a aspa de abertura é o 1º char).
fn is_unclosed_string(text: &str) -> bool {
    let Some(quote) = text
        .chars()
        .next()
        .filter(|c| matches!(c, '\'' | '"' | '`'))
    else {
        return false;
    };
    let rest = &text[quote.len_utf8()..];
    let Some(body) = rest.strip_suffix(quote) else {
        return true;
    };
    let escapes = body.chars().rev().take_while(|&c| c == '\\').count();
    escapes % 2 == 1
}

/// Whether a raw SQL expression has a `;` outside single-quoted string literals.
fn has_statement_terminator(expr: &str) -> bool {
    let mut in_string = false;
    for ch in expr.chars() {
        match ch {
            '\'' => in_string = !in_string,
            ';' if !in_string => return true,
            _ => {}
        }
    }
    false
}

pub(super) fn check_column_settings(
    cname: &str,
    ct: &[SyntaxToken],
    open_idx: usize,
    enum_ctx: Option<EnumContext<'_>>,
    out: &mut Vec<Diagnostic>,
) -> ColumnFlags {
    let mut flags = ColumnFlags::default();
    // A string aberta engole o resto da linha (inclusive o `]`): o erro real é a aspa.
    if let Some(open_quote) = ct[open_idx..]
        .iter()
        .find(|k| k.kind() == SyntaxKind::Str && is_unclosed_string(k.text()))
    {
        let start = range(open_quote).start;
        out.push(diag(
            start..start + 1,
            Severity::Error,
            "Unclosed string starting here",
        ));
        return flags;
    }
    let Some(close_rel) = ct[open_idx..]
        .iter()
        .position(|k| k.kind() == SyntaxKind::RBracket)
    else {
        out.push(diag(
            range(&ct[open_idx]),
            Severity::Error,
            "Missing `]` to close settings",
        ));
        return flags;
    };
    let close_idx = open_idx + close_rel;
    if let Some(extra) = ct.get(close_idx + 1) {
        out.push(diag(
            range(extra),
            Severity::Error,
            format!(
                "Unexpected token `{}` after `]` on column `{cname}`",
                extra.text()
            ),
        ));
    }
    let inner = &ct[open_idx + 1..close_idx];
    if inner.is_empty() {
        out.push(diag(
            range(&ct[open_idx]),
            Severity::Warning,
            format!("Empty settings block `[]` on column `{cname}`"),
        ));
        return flags;
    }

    let mut seen = SeenConstraints::default();
    for part in inner.split(|k| k.kind() == SyntaxKind::Comma) {
        if part.is_empty() {
            continue;
        }
        check_setting_part(cname, part, enum_ctx, &mut flags, &mut seen, out);
    }

    if seen.null && (seen.not_null || seen.pk) {
        out.push(diag(
            range(&ct[open_idx]),
            Severity::Error,
            format!("Conflicting constraints on column `{cname}`: cannot be both `null` and `not null`/`pk`"),
        ));
    }
    flags
}

/// Constraints de nulidade/PK vistos nos settings de uma coluna (para detectar conflitos).
#[derive(Default)]
struct SeenConstraints {
    null: bool,
    not_null: bool,
    pk: bool,
    custom_keys: std::collections::HashSet<String>,
}

/// Valida um item `kw [: valor]` dos settings de coluna.
fn check_setting_part(
    cname: &str,
    part: &[SyntaxToken],
    enum_ctx: Option<EnumContext<'_>>,
    flags: &mut ColumnFlags,
    seen: &mut SeenConstraints,
    out: &mut Vec<Diagnostic>,
) {
    let first = &part[0];
    let kw = first.text().to_ascii_lowercase();
    match kw.as_str() {
        "pk" | "unique" | "increment" => {
            if kw == "pk" {
                seen.pk = true;
                flags.is_unique_capable = true;
            } else if kw == "unique" {
                flags.is_unique_capable = true;
            }
            if let Some(extra) = part.get(1) {
                out.push(diag(
                    range(extra),
                    Severity::Error,
                    format!(
                        "Unexpected token `{}` after `{kw}` (use a comma to separate options)",
                        extra.text()
                    ),
                ));
            }
        }
        "fk" => {
            out.push(diag(
                range(first),
                Severity::Warning,
                format!(
                    "Non-standard setting `fk` on column `{cname}`: use `[ref: > table.column]` or a `Ref:` statement instead"
                ),
            ));
        }
        "primary" => {
            seen.pk = true;
            flags.is_unique_capable = true;
            let ok = part
                .get(1)
                .is_some_and(|k| k.text().eq_ignore_ascii_case("key"))
                && part.len() == 2;
            if !ok {
                out.push(diag(
                    range(first),
                    Severity::Error,
                    "Incomplete setting: expected `primary key` or `pk`",
                ));
            }
        }
        "null" => {
            seen.null = true;
            if let Some(extra) = part.get(1) {
                out.push(diag(
                    range(extra),
                    Severity::Error,
                    format!("Unexpected token `{}` after `null`", extra.text()),
                ));
            }
        }
        "not" => {
            seen.not_null = true;
            flags.has_not_null = true;
            let ok = part
                .get(1)
                .is_some_and(|k| k.text().eq_ignore_ascii_case("null"))
                && part.len() == 2;
            if !ok {
                out.push(diag(
                    range(first),
                    Severity::Error,
                    "Incomplete setting: expected `not null`",
                ));
            }
        }
        "default" | "note" | "check" | "ref" | "dep" | "delete" | "update" => {
            if kw == "default" {
                flags.has_default = true;
            }
            check_valued_setting(cname, &kw, part, enum_ctx, out);
        }
        _ => {
            if part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon) {
                if !seen.custom_keys.insert(kw.clone()) {
                    out.push(diag(
                        range(first),
                        Severity::Error,
                        format!(
                            "Duplicate custom property `{}` on column `{cname}`",
                            first.text()
                        ),
                    ));
                }
                if crate::props::parse_typed_value(&part[2..]).is_none() {
                    out.push(diag(
                        range(first),
                        Severity::Error,
                        format!(
                            "Invalid value for custom property `{}` on column `{cname}` (expected string, number, boolean, or #hex color)",
                            first.text()
                        ),
                    ));
                }
            } else {
                out.push(diag(
                    range(first),
                    Severity::Error,
                    format!(
                        "Unknown setting `{}` on column `{cname}` (expected: pk, fk, not null, unique, increment, default, check, note, ref, dep, or `key: value` custom property)",
                        first.text()
                    ),
                ));
            }
        }
    }
}

/// Valida settings com valor (`default:`, `note:`, `check:`, `ref:`, `delete:`, `update:`).
fn check_valued_setting(
    cname: &str,
    kw: &str,
    part: &[SyntaxToken],
    enum_ctx: Option<EnumContext<'_>>,
    out: &mut Vec<Diagnostic>,
) {
    let first = &part[0];
    let has_colon = part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon);
    let has_val = part.len() >= 3;
    if !has_colon || !has_val {
        out.push(diag(
            range(first),
            Severity::Error,
            format!("Setting `{kw}:` requires a value on column `{cname}`"),
        ));
    } else if matches!(kw, "delete" | "update") {
        let val: String = part[2..]
            .iter()
            .map(rowan::SyntaxToken::text)
            .collect::<Vec<_>>()
            .join(" ");
        if schema::RefAction::from_dbml_str(&val).is_none() {
            out.push(diag(
                            range(&part[2]),
                            Severity::Error,
                            format!(
                                "Invalid referential action `{val}` for `{kw}:` (expected: no action, restrict, cascade, set null, set default)"
                            ),
                        ));
        }
    } else if matches!(kw, "default" | "check") {
        if kw == "default"
            && let Some(ctx) = enum_ctx
        {
            check_enum_default(&part[2..], ctx, out);
        }
        for tok in &part[2..] {
            let raw = tok.text();
            let expr = raw
                .strip_prefix('`')
                .map_or(raw, |r| r.strip_suffix('`').unwrap_or(r));
            let raw_expr = tok.kind() != SyntaxKind::Str || raw.starts_with('`');
            if raw_expr && has_statement_terminator(expr) {
                out.push(diag(
                                range(tok),
                                Severity::Warning,
                                format!(
                                    "Raw `{kw}:` expression on column `{cname}` contains a statement terminator `;`; it is exported verbatim to SQL"
                                ),
                            ));
            }
        }
    }
}

/// `default: 'valor'` numa coluna de enum precisa ser um dos valores declarados.
fn check_enum_default(value: &[SyntaxToken], ctx: EnumContext<'_>, out: &mut Vec<Diagnostic>) {
    let [tok] = value else { return };
    if tok.kind() != SyntaxKind::Str || tok.text().starts_with('`') {
        return;
    }
    let literal = unquote(tok.text());
    if !ctx.values.iter().any(|v| v == literal) {
        out.push(diag(
            range(tok),
            Severity::Error,
            format!(
                "Default `{literal}` is not a value of enum `{}` (expected: {})",
                ctx.name,
                ctx.values.join(", ")
            ),
        ));
    }
}

pub(super) fn collect_index_uniques(
    table_name: &str,
    block: &dbml_syntax::SyntaxNode,
    col_flags: &mut HashMap<(String, String), ColumnFlags>,
    has_pk: &mut bool,
) {
    let head_toks = sig_tokens(block);
    let Some(first) = head_toks.first() else {
        return;
    };
    if !first.text().eq_ignore_ascii_case("indexes") {
        return;
    }
    let all_toks: Vec<SyntaxToken> = block
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|k| k.kind() == SyntaxKind::Newline || !k.kind().is_trivia())
        .collect();
    for line in all_toks.split(|k| k.kind() == SyntaxKind::Newline) {
        let ts: Vec<&SyntaxToken> = line
            .iter()
            .filter(|k| {
                !matches!(k.kind(), SyntaxKind::LBrace | SyntaxKind::RBrace)
                    && !k.text().eq_ignore_ascii_case("indexes")
            })
            .collect();
        let Some(open) = ts.iter().position(|k| k.kind() == SyntaxKind::LBracket) else {
            continue;
        };
        let Some(close_rel) = ts[open..]
            .iter()
            .position(|k| k.kind() == SyntaxKind::RBracket)
        else {
            continue;
        };
        let settings = &ts[open + 1..open + close_rel];
        let is_pk = settings.iter().any(|k| k.text().eq_ignore_ascii_case("pk"));
        let is_unique = settings
            .iter()
            .any(|k| k.text().eq_ignore_ascii_case("unique"));
        if !is_pk && !is_unique {
            continue;
        }
        if is_pk {
            *has_pk = true;
        }
        let target = &ts[..open];
        let single_col = if target.len() == 1
            && matches!(target[0].kind(), SyntaxKind::Ident | SyntaxKind::Str)
        {
            Some(unquote(target[0].text()))
        } else if target.len() == 3
            && target[0].kind() == SyntaxKind::LParen
            && target[2].kind() == SyntaxKind::RParen
            && matches!(target[1].kind(), SyntaxKind::Ident | SyntaxKind::Str)
        {
            Some(unquote(target[1].text()))
        } else {
            None
        };
        if let Some(cname) = single_col
            && let Some(flags) = col_flags.get_mut(&(table_name.to_string(), cname.to_string()))
        {
            flags.is_unique_capable = true;
        }
    }
}
