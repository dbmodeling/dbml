//! Projeção CST→[`Schema`]: tabelas, enums, índices, colunas, grupos e referências.

use crate::cst::{
    endpoint, extract_note, header, parse_qualified_header, qualified_member, setting,
};
use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as tokens, unquote};
use schema::{
    Column, Endpoint, EnumDef, EnumValue, Group, IndexColumn, IndexDef, IndexType, Nullability,
    Ref, RefAction, RefKind, Schema, Table,
};
use std::collections::HashMap;

pub(crate) fn resolve_aliases(schema: &mut Schema) {
    let alias_map: HashMap<String, (Option<String>, String)> = schema
        .tables
        .iter()
        .filter_map(|t| {
            t.alias
                .as_ref()
                .map(|a| (a.clone(), (t.schema.clone(), t.name.clone())))
        })
        .collect();
    if alias_map.is_empty() {
        return;
    }
    for r in &mut schema.refs {
        for ep in [&mut r.from, &mut r.to] {
            if ep.schema.is_none()
                && let Some((sch, real_name)) = alias_map.get(&ep.table)
            {
                ep.schema = sch.clone();
                ep.table = real_name.clone();
            }
        }
    }
}

pub(crate) fn table(node: &SyntaxNode, source: &str, refs: &mut Vec<Ref>) -> Option<Table> {
    let head = header(node);
    let (schema_name, name_opt, alias) = parse_qualified_header(&head, "table");
    let name = name_opt?;
    let color = setting(&head, "headercolor");
    let mut table_note = setting(&head, "note");
    let mut columns = Vec::new();
    let mut indexes = Vec::new();

    for child in node.children() {
        match child.kind() {
            SyntaxKind::Column => {
                if let Some(c) = column(&child, schema_name.as_deref(), &name, source, refs) {
                    columns.push(c);
                }
            }
            SyntaxKind::Indexes => extract_indexes(&child, &mut indexes),
            SyntaxKind::Block => {
                if tokens(&child)
                    .first()
                    .is_some_and(|t| t.text().eq_ignore_ascii_case("indexes"))
                {
                    extract_indexes(&child, &mut indexes);
                }
            }
            SyntaxKind::Note if table_note.is_none() => {
                table_note = extract_note(&child);
            }
            _ => {}
        }
    }
    Some(Table {
        name,
        columns,
        color,
        schema: schema_name,
        alias,
        note: table_note,
        indexes,
    })
}

pub(crate) fn enum_def(node: &SyntaxNode) -> Option<EnumDef> {
    let head = header(node);
    let (schema, name_opt, _) = parse_qualified_header(&head, "enum");
    let name = name_opt?;
    let mut values = Vec::new();
    for col in node.children().filter(|n| n.kind() == SyntaxKind::Column) {
        let toks = tokens(&col);
        let Some(first) = toks
            .first()
            .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        else {
            continue;
        };
        let val_note = setting(&toks, "note");
        values.push(EnumValue {
            name: unquote(first.text()).to_string(),
            note: val_note,
        });
    }
    Some(EnumDef {
        schema,
        name,
        values,
    })
}

fn extract_indexes(block: &SyntaxNode, out: &mut Vec<IndexDef>) {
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
        if ts.is_empty() {
            continue;
        }
        let open = ts.iter().position(|k| k.kind() == SyntaxKind::LBracket);
        let col_slice = match open {
            Some(i) => &ts[..i],
            None => &ts[..],
        };
        let columns: Vec<IndexColumn> = col_slice
            .iter()
            .filter(|k| matches!(k.kind(), SyntaxKind::Ident | SyntaxKind::Str))
            .map(|k| {
                let raw = k.text();
                if k.kind() == SyntaxKind::Str && raw.starts_with('`') && raw.ends_with('`') {
                    IndexColumn::Expression(unquote(raw).to_string())
                } else {
                    IndexColumn::Column(unquote(raw).to_string())
                }
            })
            .collect();
        if columns.is_empty() {
            continue;
        }

        let mut unique = false;
        let mut pk = false;
        let mut name = None;
        let mut index_type = None;
        if let Some(open_i) = open
            && let Some(close_rel) = ts[open_i..]
                .iter()
                .position(|k| k.kind() == SyntaxKind::RBracket)
        {
            for part in ts[open_i + 1..open_i + close_rel].split(|k| k.kind() == SyntaxKind::Comma)
            {
                let Some(first) = part.first() else { continue };
                let kw = first.text().to_ascii_lowercase();
                if kw == "unique" {
                    unique = true;
                } else if kw == "pk" {
                    pk = true;
                } else if kw == "name"
                    && part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon)
                    && let Some(val) = part.get(2)
                {
                    name = Some(unquote(val.text()).to_string());
                } else if kw == "type"
                    && part.get(1).is_some_and(|k| k.kind() == SyntaxKind::Colon)
                    && let Some(val) = part.get(2)
                {
                    index_type = IndexType::from_dbml_str(unquote(val.text()));
                }
            }
        }

        out.push(IndexDef {
            columns,
            unique,
            pk,
            name,
            index_type,
        });
    }
}

fn column(
    node: &SyntaxNode,
    table_schema: Option<&str>,
    table: &str,
    source: &str,
    refs: &mut Vec<Ref>,
) -> Option<Column> {
    let toks = tokens(node);
    let name = unquote(toks.first()?.text()).to_string();
    // tipo: tokens após o nome até `[`, incluindo `(…)`, ex.: varchar(255)
    let mut ty = String::new();
    let mut i = 1;
    while i < toks.len() && toks[i].kind() != SyntaxKind::LBracket {
        ty.push_str(toks[i].text());
        i += 1;
    }
    let (mut pk, mut fk, mut not_null, mut unique, mut increment) =
        (false, false, false, false, false);
    let mut nullability = Nullability::Unspecified;
    let mut default_value = None;
    let mut col_note = None;
    let mut col_check = None;

    if i < toks.len() {
        let close_rel = toks[i..]
            .iter()
            .position(|t| t.kind() == SyntaxKind::RBracket)
            .unwrap_or(toks.len() - i);
        let settings = &toks[i + 1..i + close_rel];
        let setting_texts: Vec<&str> = settings.iter().map(rowan::SyntaxToken::text).collect();
        let (on_delete, on_update) = parse_ref_actions(&setting_texts);

        for part in settings.split(|t| t.kind() == SyntaxKind::Comma) {
            let Some(first) = part.first() else { continue };
            let kw = first.text().to_ascii_lowercase();
            match kw.as_str() {
                "pk" | "primary" => pk = true,
                "fk" => fk = true,
                "unique" => unique = true,
                "increment" => increment = true,
                "null" => nullability = Nullability::Nullable,
                "not"
                    if part
                        .get(1)
                        .is_some_and(|t| t.text().eq_ignore_ascii_case("null")) =>
                {
                    not_null = true;
                    nullability = Nullability::NotNull;
                }
                "default"
                    if part.get(1).is_some_and(|t| t.kind() == SyntaxKind::Colon)
                        && part.len() >= 3 =>
                {
                    if let (Some(vs), Some(ve)) = (part.get(2), part.last()) {
                        let s = usize::from(vs.text_range().start());
                        let e = usize::from(ve.text_range().end());
                        if s <= e && e <= source.len() {
                            default_value = Some(source[s..e].to_string());
                        }
                    }
                }
                "note"
                    if part.get(1).is_some_and(|t| t.kind() == SyntaxKind::Colon)
                        && part.len() >= 3 =>
                {
                    if let Some(val) = part.get(2) {
                        col_note = Some(unquote(val.text()).to_string());
                    }
                }
                "check"
                    if part.get(1).is_some_and(|t| t.kind() == SyntaxKind::Colon)
                        && part.len() >= 3 =>
                {
                    if let (Some(vs), Some(ve)) = (part.get(2), part.last()) {
                        let s = usize::from(vs.text_range().start());
                        let e = usize::from(ve.text_range().end());
                        if s <= e && e <= source.len() {
                            col_check = Some(unquote(source[s..e].trim()).to_string());
                        }
                    }
                }
                "ref" => {
                    fk = true;
                    let rest: Vec<&str> = part[1..].iter().map(rowan::SyntaxToken::text).collect();
                    if let Some(mut r) = parse_ref_tail(
                        &rest,
                        Endpoint {
                            schema: table_schema.map(str::to_string),
                            table: table.into(),
                            column: name.clone(),
                            columns: vec![name.clone()],
                        },
                    ) {
                        r.on_delete = on_delete;
                        r.on_update = on_update;
                        refs.push(r);
                    }
                }
                _ => {}
            }
        }
    }
    Some(Column {
        name,
        ty,
        pk,
        fk,
        not_null,
        unique,
        default_value,
        increment,
        nullability,
        note: col_note,
        check: col_check,
    })
}

pub(crate) fn group(node: &SyntaxNode) -> Option<Group> {
    let head = header(node);
    let name = head
        .iter()
        .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .nth(1)
        .map(|t| unquote(t.text()).to_string())?;
    let color = setting(&head, "color");
    let tables = node
        .children()
        .filter(|n| n.kind() == SyntaxKind::Column)
        .filter_map(|n| qualified_member(&tokens(&n)))
        .collect();
    Some(Group {
        name,
        tables,
        color,
    })
}

/// `: > users.id` (a partir do token depois de `ref`) com a origem já conhecida.
fn parse_ref_tail(rest: &[&str], from: Endpoint) -> Option<Ref> {
    let rest: Vec<&str> = rest.iter().copied().filter(|s| *s != ":").collect();
    let kind = RefKind::from_dbml_op(rest.first()?)?;
    let (to, _) = endpoint(&rest[1..])?;
    Some(Ref {
        from,
        to,
        kind,
        on_delete: None,
        on_update: None,
    })
}

fn parse_ref_actions(toks: &[&str]) -> (Option<RefAction>, Option<RefAction>) {
    let mut on_delete = None;
    let mut on_update = None;
    for part in toks.split(|t| *t == "," || *t == "[" || *t == "]") {
        let Some((key, rest)) = part.split_first() else {
            continue;
        };
        if rest.first().copied() != Some(":") || rest.len() < 2 {
            continue;
        }
        let val = rest[1..].join(" ");
        let action = RefAction::from_dbml_str(&val);
        if key.eq_ignore_ascii_case("delete") {
            on_delete = action;
        } else if key.eq_ignore_ascii_case("update") {
            on_update = action;
        }
    }
    (on_delete, on_update)
}

/// `Ref [nome]: a.b > c.d` ou `Ref: s.a.(x, y) > s.c.(x, y)`
pub(crate) fn top_level_ref(node: &SyntaxNode) -> Option<Ref> {
    let toks = tokens(node);
    let texts: Vec<&str> = toks.iter().map(rowan::SyntaxToken::text).collect();
    let colon = texts.iter().position(|t| *t == ":")?;
    let body = &texts[colon + 1..];
    let (from, mut k) = endpoint(body)?;
    // operador logo após o endpoint `from`; `<` `>` `-` `<>` podem vir como um ou dois tokens `Other`
    let mut op = String::new();
    while k < body.len() && matches!(body[k], "<" | ">" | "-") {
        op.push_str(body[k]);
        k += 1;
    }
    let kind = RefKind::from_dbml_op(&op)?;
    let (to, to_len) = endpoint(&body[k..])?;
    let (on_delete, on_update) = parse_ref_actions(&body[k + to_len..]);
    Some(Ref {
        from,
        to,
        kind,
        on_delete,
        on_update,
    })
}
