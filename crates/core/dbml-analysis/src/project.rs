//! Projeção CST→[`Schema`]: tabelas, enums, índices, colunas, grupos e referências.

use crate::cst::{
    endpoint, extract_note, header, parse_qualified_header, qualified_member, setting,
};
use crate::dep::extract_inline_deps;
use crate::props::{
    COLUMN_NATIVE_KEYS, GROUP_NATIVE_KEYS, REF_NATIVE_KEYS, TABLE_NATIVE_KEYS,
    extract_inline_custom_props,
};
use crate::records::{count_record_rows, extract_records};
use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as tokens, unquote};
use schema::{
    Column, Dep, DepEndpoint, Endpoint, EnumDef, EnumValue, Group, IndexColumn, IndexDef,
    IndexType, Nullability, Ref, RefAction, RefKind, Schema, Table, TablePartialDef,
};
use std::collections::{HashMap, HashSet};

/// Parsed `TablePartial` together with any inline refs declared on its columns.
pub(crate) struct PartialTemplate {
    pub(crate) def: TablePartialDef,
    /// Inline refs on partial columns, keyed by column name (the `from` table is filled in on injection).
    pub(crate) column_refs: Vec<(String, Ref)>,
}

pub(crate) fn table_partial(node: &SyntaxNode, source: &str) -> Option<PartialTemplate> {
    let head = header(node);
    let (_, name_opt, _) = parse_qualified_header(&head, "tablepartial");
    let name = name_opt?;
    let color = setting(&head, "headercolor");
    let mut partial_note = setting(&head, "note");
    let mut columns = Vec::new();
    let mut indexes = Vec::new();
    let mut column_refs = Vec::new();

    for child in node.children() {
        match child.kind() {
            SyntaxKind::Column => {
                let mut col_refs = Vec::new();
                if let Some(c) = column(&child, None, &name, source, &mut col_refs, &mut Vec::new())
                {
                    for r in col_refs {
                        column_refs.push((c.name.clone(), r));
                    }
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
            SyntaxKind::Note if partial_note.is_none() => {
                partial_note = extract_note(&child);
            }
            _ => {}
        }
    }

    Some(PartialTemplate {
        def: TablePartialDef {
            name,
            columns,
            color,
            note: partial_note,
            indexes,
        },
        column_refs,
    })
}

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
    let mut deps = std::mem::take(&mut schema.deps);
    for edge in deps.iter_mut().flat_map(|d| &mut d.edges) {
        resolve_dep_alias(&mut edge.upstream, schema);
        resolve_dep_alias(&mut edge.downstream, schema);
    }
    schema.deps = deps;
}

/// Replaces a table alias (`Table users as U`) in `ep` by the real table name.
pub(crate) fn resolve_dep_alias(ep: &mut DepEndpoint, schema: &Schema) {
    if ep.schema.is_none()
        && let Some(t) = schema
            .tables
            .iter()
            .find(|t| t.alias.as_deref() == Some(ep.table.as_str()))
    {
        ep.schema.clone_from(&t.schema);
        ep.table.clone_from(&t.name);
    }
}

enum TableBodySlot {
    Local(Column),
    Injection(String),
}

#[expect(
    clippy::too_many_lines,
    reason = "Single-pass table body projection + TablePartial resolution per D3"
)]
pub(crate) fn table(
    node: &SyntaxNode,
    source: &str,
    partials_map: &HashMap<String, &PartialTemplate>,
    refs: &mut Vec<Ref>,
    deps: &mut Vec<Dep>,
) -> Option<Table> {
    let head = header(node);
    let (schema_name, name_opt, alias) = parse_qualified_header(&head, "table");
    let name = name_opt?;
    let mut color = setting(&head, "headercolor");
    let mut table_note = setting(&head, "note");
    let properties = extract_inline_custom_props(&head, TABLE_NATIVE_KEYS);

    // Inline `[dep: <- upstream]` / `[dep: -> downstream]` on table header
    let table_ep = DepEndpoint {
        schema: schema_name.clone(),
        table: name.clone(),
        column: None,
    };
    deps.extend(extract_inline_deps(&head, &table_ep));

    let mut slots: Vec<TableBodySlot> = Vec::new();
    let mut partials: Vec<String> = Vec::new();
    let mut indexes = Vec::new();
    let mut nested_records_node: Option<SyntaxNode> = None;

    for child in node.children() {
        match child.kind() {
            SyntaxKind::Column => {
                if let Some(c) = column(&child, schema_name.as_deref(), &name, source, refs, deps) {
                    slots.push(TableBodySlot::Local(c));
                }
            }
            SyntaxKind::Injection => {
                if let Some(p_name) = parse_injection_name(&child) {
                    partials.push(p_name.clone());
                    slots.push(TableBodySlot::Injection(p_name));
                }
            }
            SyntaxKind::Records => {
                if nested_records_node.is_none() {
                    nested_records_node = Some(child);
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

    // D3: Resolve TablePartial injections following @dbml/core processPartials rules:
    // 1. Local columns claim their names first.
    // 2. Partials are processed last-to-first: later partial wins over earlier partial;
    //    losing columns are discarded.
    // 3. Surviving partial columns are placed at the exact slot of their `~partial`.
    // 4. Only `note` and `headerColor` are inherited (when not set locally / by later partial).
    // 5. Indexes are appended without deduplication.
    let mut claimed: HashSet<String> = slots
        .iter()
        .filter_map(|s| match s {
            TableBodySlot::Local(c) => Some(c.name.clone()),
            TableBodySlot::Injection(_) => None,
        })
        .collect();

    let mut resolved_per_slot: HashMap<usize, Vec<Column>> = HashMap::new();
    for (idx, slot) in slots.iter().enumerate().rev() {
        let TableBodySlot::Injection(p_name) = slot else {
            continue;
        };
        let Some(tmpl) = partials_map.get(p_name) else {
            continue;
        };
        if table_note.is_none() && tmpl.def.note.is_some() {
            table_note.clone_from(&tmpl.def.note);
        }
        if color.is_none() && tmpl.def.color.is_some() {
            color.clone_from(&tmpl.def.color);
        }
        let mut kept = Vec::new();
        for col in &tmpl.def.columns {
            if claimed.insert(col.name.clone()) {
                let mut inherited = col.clone();
                inherited.origin = Some(p_name.clone());
                kept.push(inherited);
                for (ref_col, r) in &tmpl.column_refs {
                    if ref_col == &col.name {
                        let mut inst = r.clone();
                        inst.from.schema.clone_from(&schema_name);
                        inst.from.table.clone_from(&name);
                        refs.push(inst);
                    }
                }
            }
        }
        resolved_per_slot.insert(idx, kept);
        indexes.extend(tmpl.def.indexes.iter().cloned());
    }

    let mut columns = Vec::new();
    for (idx, slot) in slots.into_iter().enumerate() {
        match slot {
            TableBodySlot::Local(c) => columns.push(c),
            TableBodySlot::Injection(_) => {
                if let Some(cols) = resolved_per_slot.remove(&idx) {
                    columns.extend(cols);
                }
            }
        }
    }

    // Propagate composite/indexed `[pk]` declarations onto their member columns so canvas
    // badges, `keys_only` detail mode, and linters treat them as primary key columns (#221).
    for ix in &indexes {
        if ix.pk {
            for ic in &ix.columns {
                if let Some(col_name) = ic.column_name()
                    && let Some(col) = columns.iter_mut().find(|c| c.name == col_name)
                {
                    col.pk = true;
                }
            }
        }
    }

    let (record_count, records) = if let Some(rec_node) = nested_records_node {
        let implicit_cols: Vec<String> = columns.iter().map(|c| c.name.clone()).collect();
        let cnt = count_record_rows(&rec_node);
        let tbl_records = extract_records(&rec_node, Some(&implicit_cols));
        (cnt, Some(tbl_records))
    } else {
        (0, None)
    };

    Some(Table {
        name,
        columns,
        hidden_columns: Vec::new(),
        color,
        schema: schema_name,
        alias,
        note: table_note,
        indexes,
        partials,
        properties,
        record_count,
        records,
    })
}

pub(crate) fn parse_injection_name(node: &SyntaxNode) -> Option<String> {
    let toks = tokens(node);
    toks.iter()
        .find(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .map(|t| unquote(t.text()).to_string())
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

/// Extrai o tipo de uma coluna até `[` de settings, preservando `[]` de array colado ao tipo (#226).
fn extract_column_type(toks: &[SyntaxToken]) -> (String, usize) {
    let mut ty = String::new();
    let mut i = 1;
    while i < toks.len() {
        if toks[i].kind() == SyntaxKind::LBracket {
            let is_array = i > 1
                && toks[i - 1].text_range().end() == toks[i].text_range().start()
                && toks
                    .get(i + 1)
                    .is_some_and(|k| k.kind() == SyntaxKind::RBracket);
            if is_array {
                ty.push_str("[]");
                i += 2;
                continue;
            }
            break;
        }
        ty.push_str(toks[i].text());
        i += 1;
    }
    (ty, i)
}

fn column(
    node: &SyntaxNode,
    table_schema: Option<&str>,
    table: &str,
    source: &str,
    refs: &mut Vec<Ref>,
    deps: &mut Vec<Dep>,
) -> Option<Column> {
    let toks = tokens(node);
    let name = unquote(toks.first()?.text()).to_string();
    let (ty, i) = extract_column_type(&toks);
    let (mut pk, mut fk, mut not_null, mut unique, mut increment) =
        (false, false, false, false, false);
    let mut nullability = Nullability::Unspecified;
    let mut default_value = None;
    let mut col_note = None;
    let mut col_check = None;
    let properties = extract_inline_custom_props(&toks, COLUMN_NATIVE_KEYS);

    let col_ep = DepEndpoint {
        schema: table_schema.map(str::to_string),
        table: table.to_string(),
        column: Some(name.clone()),
    };
    deps.extend(extract_inline_deps(&toks, &col_ep));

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
        origin: None,
        properties,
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
    let mut group_note = setting(&head, "note");
    if group_note.is_none() {
        group_note = node
            .children()
            .find(|n| n.kind() == SyntaxKind::Note)
            .and_then(|n| extract_note(&n));
    }
    let properties = extract_inline_custom_props(&head, GROUP_NATIVE_KEYS);
    let tables = node
        .children()
        .filter(|n| n.kind() == SyntaxKind::Column)
        .filter_map(|n| qualified_member(&tokens(&n)))
        .collect();
    Some(Group {
        name,
        tables,
        color,
        note: group_note,
        properties,
    })
}

/// `DiagramView <name> { Tables { ... } }` (sintaxe DBML de abril de 2026, #219).
pub(crate) fn diagram_view(node: &SyntaxNode) -> Option<schema::DiagramView> {
    let head = header(node);
    let name = head
        .iter()
        .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .nth(1)
        .map(|t| unquote(t.text()).to_string())?;
    let view_note = node
        .children()
        .find(|n| n.kind() == SyntaxKind::Note)
        .and_then(|n| extract_note(&n))
        .or_else(|| setting(&head, "note"));
    let mut tables = Vec::new();
    for block in node.children().filter(|n| n.kind() == SyntaxKind::Block) {
        let btoks = tokens(&block);
        let Some(first) = btoks.first() else { continue };
        if !first.text().eq_ignore_ascii_case("tables") {
            continue;
        }
        let all: Vec<SyntaxToken> = block
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|k| k.kind() == SyntaxKind::Newline || !k.kind().is_trivia())
            .collect();
        for line in all.split(|k| k.kind() == SyntaxKind::Newline) {
            let line_toks: Vec<SyntaxToken> = line
                .iter()
                .filter(|k| {
                    !matches!(k.kind(), SyntaxKind::LBrace | SyntaxKind::RBrace)
                        && !k.text().eq_ignore_ascii_case("tables")
                })
                .cloned()
                .collect();
            if let Some(member) = qualified_member(&line_toks) {
                tables.push(member);
            }
        }
    }
    Some(schema::DiagramView {
        name,
        tables,
        note: view_note,
    })
}

/// `: > users.id` ou `: >? users.id` (a partir do token depois de `ref`) com a origem já conhecida.
fn parse_ref_tail(rest: &[&str], from: Endpoint) -> Option<Ref> {
    let rest: Vec<&str> = rest.iter().copied().filter(|s| *s != ":").collect();
    let mut k = 0;
    let mut op = String::new();
    while k < rest.len() && RefKind::is_op_token(rest[k]) {
        op.push_str(rest[k]);
        k += 1;
    }
    let (kind, from_optional, to_optional) = RefKind::parse_dbml_op(&op)?;
    let (to, _) = endpoint(&rest[k..])?;
    Some(Ref {
        from,
        to,
        kind,
        from_optional,
        to_optional,
        ..Default::default()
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
    let name = toks[..colon]
        .iter()
        .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .nth(1)
        .map(|t| unquote(t.text()).to_string());
    let body = &texts[colon + 1..];
    let (from, mut k) = endpoint(body)?;
    // operador logo após o endpoint `from`; `<` `>` `-` `<>` e `?` podem vir como múltiplos tokens `Other`
    let mut op = String::new();
    while k < body.len() && RefKind::is_op_token(body[k]) {
        op.push_str(body[k]);
        k += 1;
    }
    let (kind, from_optional, to_optional) = RefKind::parse_dbml_op(&op)?;
    let (to, to_len) = endpoint(&body[k..])?;
    let (on_delete, on_update) = parse_ref_actions(&body[k + to_len..]);
    let properties = extract_inline_custom_props(&toks, REF_NATIVE_KEYS);
    Some(Ref {
        name,
        from,
        to,
        kind,
        from_optional,
        to_optional,
        on_delete,
        on_update,
        properties,
    })
}
