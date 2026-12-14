//! Parsing and projection of DBML Data Lineage (`Dep`) declarations (D14).

use std::collections::BTreeMap;

use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as tokens, unquote};
use schema::{CustomProperty, CustomPropertyKind, Dep, DepEdge, DepEndpoint};

use crate::cst::{header, setting};
use crate::props::{DEP_NATIVE_KEYS, extract_inline_custom_props, parse_typed_value};

/// Parses a `[schema.]table[.column]` endpoint from a slice of tokens.
pub(crate) fn parse_dep_endpoint(toks: &[SyntaxToken]) -> Option<DepEndpoint> {
    let parts: Vec<String> = toks
        .iter()
        .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .map(|t| unquote(t.text()).to_string())
        .collect();
    match parts.len() {
        1 => Some(DepEndpoint {
            schema: None,
            table: parts[0].clone(),
            column: None,
        }),
        2 => Some(DepEndpoint {
            schema: None,
            table: parts[0].clone(),
            column: Some(parts[1].clone()),
        }),
        3 => Some(DepEndpoint {
            schema: Some(parts[0].clone()),
            table: parts[1].clone(),
            column: Some(parts[2].clone()),
        }),
        _ => None,
    }
}

/// Resolves an ambiguous 2-part `DepEndpoint` (`a.b`) against known schemas/tables:
/// if `a` is a schema qualifier of table `b`, converts `(None, a, Some(b))` into `(Some(a), b, None)`.
pub(crate) fn disambiguate_dep_endpoint(ep: &mut DepEndpoint, schema: &schema::Schema) {
    if ep.schema.is_none()
        && let Some(second) = ep.column.as_deref()
        && schema.table_by(Some(&ep.table), second).is_some()
        && schema.table_by(None, &ep.table).is_none()
    {
        ep.schema = Some(ep.table.clone());
        ep.table = second.to_string();
        ep.column = None;
    }
}

/// Parses a single `lhs -> rhs` or `lhs <- rhs` token slice into a normalized [`DepEdge`].
pub(crate) fn parse_dep_edge_tokens(toks: &[SyntaxToken]) -> Option<DepEdge> {
    let arrow_i = toks.iter().position(|t| t.kind() == SyntaxKind::Arrow)?;
    let lhs = parse_dep_endpoint(&toks[..arrow_i])?;
    let rhs_slice = match toks[arrow_i + 1..]
        .iter()
        .position(|t| t.kind() == SyntaxKind::LBracket)
    {
        Some(b) => &toks[arrow_i + 1..arrow_i + 1 + b],
        None => &toks[arrow_i + 1..],
    };
    let rhs = parse_dep_endpoint(rhs_slice)?;
    if toks[arrow_i].text() == "->" {
        Some(DepEdge {
            upstream: lhs,
            downstream: rhs,
        })
    } else {
        Some(DepEdge {
            upstream: rhs,
            downstream: lhs,
        })
    }
}

/// Projects a top-level `SyntaxKind::Dep` node (short or block form) into a [`Dep`].
pub(crate) fn top_level_dep(node: &SyntaxNode) -> Option<Dep> {
    let head = header(node);
    let is_block = node
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::LBrace);

    if !is_block {
        // Short form: `Dep: a -> b [settings]`
        let toks = tokens(node);
        let colon_pos = toks.iter().position(|t| t.kind() == SyntaxKind::Colon)?;
        let edge = parse_dep_edge_tokens(&toks[colon_pos + 1..])?;
        let dep_note = setting(&toks, "note");
        let dep_color = setting(&toks, "color");
        let properties = extract_inline_custom_props(&toks, DEP_NATIVE_KEYS);
        return Some(Dep {
            name: None,
            edges: vec![edge],
            note: dep_note,
            color: dep_color,
            properties,
        });
    }

    // Block form: `Dep [name] [settings] { edges / settings }`
    let name = head
        .iter()
        .take_while(|t| t.kind() != SyntaxKind::LBracket)
        .filter(|t| matches!(t.kind(), SyntaxKind::Ident | SyntaxKind::Str))
        .nth(1)
        .map(|t| unquote(t.text()).to_string());
    let mut dep_note = setting(&head, "note");
    let mut dep_color = setting(&head, "color");
    let mut properties: BTreeMap<String, CustomProperty> =
        extract_inline_custom_props(&head, DEP_NATIVE_KEYS);
    let mut edges = Vec::new();

    for child in node.children() {
        match child.kind() {
            SyntaxKind::DepEdge => {
                let ct = tokens(&child);
                if let Some(edge) = parse_dep_edge_tokens(&ct) {
                    edges.push(edge);
                }
            }
            SyntaxKind::Column | SyntaxKind::Note => {
                let ct = tokens(&child);
                if ct.len() >= 3 && ct[1].kind() == SyntaxKind::Colon {
                    let key = unquote(ct[0].text());
                    if let Some((val, kind)) = parse_typed_value(&ct[2..]) {
                        if key.eq_ignore_ascii_case("note") && kind == CustomPropertyKind::String {
                            dep_note = Some(val);
                        } else if key.eq_ignore_ascii_case("color")
                            && kind == CustomPropertyKind::Color
                        {
                            dep_color = Some(val);
                        } else {
                            properties.insert(
                                key.to_string(),
                                CustomProperty {
                                    key: key.to_string(),
                                    value: val,
                                    kind,
                                },
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if edges.is_empty() && name.is_none() {
        return None;
    }
    Some(Dep {
        name,
        edges,
        note: dep_note,
        color: dep_color,
        properties,
    })
}

/// Extracts inline `[dep: <- x]` or `[dep: -> x]` declarations from bracket tokens
/// of a `Table` header or `Column`.
pub(crate) fn extract_inline_deps(toks: &[SyntaxToken], self_ep: &DepEndpoint) -> Vec<Dep> {
    let mut out = Vec::new();
    let Some(open) = toks.iter().position(|t| t.kind() == SyntaxKind::LBracket) else {
        return out;
    };
    let close = toks[open..]
        .iter()
        .position(|t| t.kind() == SyntaxKind::RBracket)
        .map_or(toks.len(), |r| open + r);
    for part in toks[open + 1..close].split(|t| t.kind() == SyntaxKind::Comma) {
        let Some(first) = part.first() else { continue };
        if !first.text().eq_ignore_ascii_case("dep") {
            continue;
        }
        let Some(arrow_i) = part.iter().position(|t| t.kind() == SyntaxKind::Arrow) else {
            continue;
        };
        let Some(other) = parse_dep_endpoint(&part[arrow_i + 1..]) else {
            continue;
        };
        let edge = if part[arrow_i].text() == "->" {
            DepEdge {
                upstream: self_ep.clone(),
                downstream: other,
            }
        } else {
            DepEdge {
                upstream: other,
                downstream: self_ep.clone(),
            }
        };
        out.push(Dep {
            edges: vec![edge],
            ..Default::default()
        });
    }
    out
}
