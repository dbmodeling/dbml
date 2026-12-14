//! Minimal textual edits for DBML Custom Properties (inline `[k: v]` and `Metadata` blocks, D13).

use dbml_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, descendant_tokens as sig, parse, unquote};
use schema::{
    COLUMN_NATIVE_KEYS, CustomProperty, CustomPropertyKind, GROUP_NATIVE_KEYS, TABLE_NATIVE_KEYS,
};

use crate::model::{
    apply, block_range, find_effective_column, find_table, header_tokens, line_of, range,
    remove_list_item, setting_is, settings,
};

/// Target element for setting or removing a DBML custom property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyTarget<'a> {
    /// A table (`[schema.]table`).
    Table(&'a str),
    /// A column on a table (`[schema.]table`, `column`).
    Column {
        /// Qualified or bare table name.
        table: &'a str,
        /// Column name.
        column: &'a str,
    },
    /// A `TableGroup` by name.
    Group(&'a str),
}

impl PropertyTarget<'_> {
    const fn native_keys(&self) -> &'static [&'static str] {
        match self {
            Self::Table(_) => TABLE_NATIVE_KEYS,
            Self::Column { .. } => COLUMN_NATIVE_KEYS,
            Self::Group(_) => GROUP_NATIVE_KEYS,
        }
    }
}

/// Converts what the user typed into a valid property literal: numbers, booleans, `#hex` colors
/// and quoted strings stay as they are; anything else becomes a quoted string.
#[must_use]
pub fn property_literal(input: &str) -> String {
    let input = input.trim();
    let toks = sig(&parse(input).syntax());
    let is_literal = match toks.as_slice() {
        [t] => match t.kind() {
            SyntaxKind::Number | SyntaxKind::Color => true,
            SyntaxKind::Str => !t.text().starts_with('`') && is_closed_string(t.text()),
            SyntaxKind::Ident => {
                t.text().eq_ignore_ascii_case("true") || t.text().eq_ignore_ascii_case("false")
            }
            _ => false,
        },
        _ => false,
    };
    if is_literal {
        input.to_string()
    } else {
        quoted(input)
    }
}

pub(crate) fn is_closed_string(text: &str) -> bool {
    text.len() >= 2 && text.chars().next() == text.chars().last()
}

pub(crate) fn quoted(value: &str) -> String {
    CustomProperty {
        key: String::new(),
        value: value.to_string(),
        kind: CustomPropertyKind::String,
    }
    .to_dbml_literal()
}

fn key_literal(key: &str) -> String {
    if key.chars().all(|c| c.is_alphanumeric() || c == '_') && !key.starts_with(char::is_numeric) {
        key.to_string()
    } else {
        format!("\"{}\"", key.replace('"', ""))
    }
}

/// Everywhere a property of `target` can live in the text.
struct Location {
    /// Non-trivia tokens holding the inline `[...]` (header or column line).
    inline: Vec<SyntaxToken>,
    /// `Metadata` blocks of the target, in document order.
    metadata: Vec<SyntaxNode>,
}

fn locate(root: &SyntaxNode, target: &PropertyTarget<'_>) -> Option<Location> {
    let inline = match target {
        PropertyTarget::Table(table) => header_tokens(&find_table(root, table)?),
        PropertyTarget::Column { table, column } => {
            sig(&find_effective_column(root, &find_table(root, table)?, column)?.0)
        }
        PropertyTarget::Group(group) => root
            .children()
            .filter(|n| n.kind() == SyntaxKind::TableGroup)
            .map(|n| header_tokens(&n))
            .find(|head| {
                head.get(1)
                    .is_some_and(|name| unquote(name.text()) == *group)
            })?,
    };
    let metadata = root
        .children()
        .filter(|n| n.kind() == SyntaxKind::Metadata && describes(n, target))
        .collect();
    Some(Location { inline, metadata })
}

fn describes(meta: &SyntaxNode, target: &PropertyTarget<'_>) -> bool {
    let (want_kind, want_target) = match target {
        PropertyTarget::Table(t) => ("table", (*t).to_string()),
        PropertyTarget::Column { table, column } => ("column", format!("{table}.{column}")),
        PropertyTarget::Group(g) => ("tablegroup", (*g).to_string()),
    };
    let head = header_tokens(meta);
    if head.len() < 3 || !head[1].text().eq_ignore_ascii_case(want_kind) {
        return false;
    }
    let cited: String = head[2..].iter().map(|t| unquote(t.text())).collect();
    cited.strip_prefix("public.").unwrap_or(&cited) == want_target
}

/// `key: value` lines of `key` in a `Metadata` block.
fn metadata_entries(meta: &SyntaxNode, key: &str) -> Vec<SyntaxNode> {
    meta.children()
        .filter(|n| matches!(n.kind(), SyntaxKind::Column | SyntaxKind::Note))
        .filter(|n| {
            let toks = sig(n);
            toks.len() >= 3
                && toks[1].kind() == SyntaxKind::Colon
                && unquote(toks[0].text()).eq_ignore_ascii_case(key)
        })
        .collect()
}

fn node_range(n: &SyntaxNode) -> std::ops::Range<usize> {
    usize::from(n.text_range().start())..usize::from(n.text_range().end())
}

/// Sets (`Some(value_literal)`) or removes (`None`) a custom property `key` on `target`.
///
/// Follows D13: an existing key is edited where it lives (the last `Metadata` entry wins over the
/// inline one); a new key goes to the inline `[...]`. Removing clears every place that defines
/// the key, otherwise an overridden value would come back.
#[must_use]
pub(crate) fn set_custom_property(
    text: &str,
    target: PropertyTarget<'_>,
    key: &str,
    value_literal: Option<&str>,
) -> Option<String> {
    let root = parse(text).syntax();
    let place = locate(&root, &target)?;
    let Some(value) = value_literal else {
        return Some(remove_property(text, &place, key));
    };
    let effective = place
        .metadata
        .iter()
        .flat_map(|m| metadata_entries(m, key))
        .last();
    if let Some(entry) = effective {
        let toks = sig(&entry);
        let value_range = range(toks.get(2)?).start..range(toks.last()?).end;
        return Some(apply(text, vec![(value_range, value.to_string())]));
    }
    let edit = if let Some(s) = settings(&place.inline) {
        if let Some(part) = s.parts.iter().find(|p| setting_is(p, key)) {
            let whole = range(part.first()?).start..range(part.last()?).end;
            (whole, format!("{}: {value}", part[0].text()))
        } else {
            let at = range(&s.close).start;
            let sep = if s.parts.is_empty() { "" } else { ", " };
            (at..at, format!("{sep}{}: {value}", key_literal(key)))
        }
    } else {
        let at = range(place.inline.last()?).end;
        (at..at, format!(" [{}: {value}]", key_literal(key)))
    };
    Some(apply(text, vec![edit]))
}

fn remove_property(text: &str, place: &Location, key: &str) -> String {
    let mut edits = Vec::new();
    for meta in &place.metadata {
        let entries = metadata_entries(meta, key);
        if !entries.is_empty() && entries.len() == meta.children().count() {
            edits.push((block_range(text, meta), String::new()));
        } else {
            edits.extend(
                entries
                    .iter()
                    .map(|e| (line_of(text, node_range(e)), String::new())),
            );
        }
    }
    if let Some(s) = settings(&place.inline)
        && let Some(index) = s.parts.iter().position(|p| setting_is(p, key))
    {
        let (open, close) = (range(&s.open), range(&s.close));
        if s.parts.len() == 1 {
            let start = text[..open.start].trim_end().len();
            edits.push((start..close.end, String::new()));
        } else {
            let inner: Vec<SyntaxToken> = place
                .inline
                .iter()
                .filter(|t| range(t).start >= open.end && range(t).end <= close.start)
                .cloned()
                .collect();
            edits.extend(remove_list_item(&inner, index).map(|r| (r, String::new())));
        }
    }
    apply(text, edits)
}

/// Key tokens of every definition of `key` on `target`, inline or in `Metadata`.
fn definitions(text: &str, target: &PropertyTarget<'_>, key: &str) -> Option<Vec<SyntaxToken>> {
    let place = locate(&parse(text).syntax(), target)?;
    let in_metadata = place
        .metadata
        .iter()
        .flat_map(|m| metadata_entries(m, key))
        .filter_map(|e| sig(&e).into_iter().next());
    let inline = settings(&place.inline)
        .into_iter()
        .flat_map(|s| s.parts)
        .filter(|p| setting_is(p, key))
        .filter_map(|p| p.into_iter().next());
    Some(in_metadata.chain(inline).collect())
}

/// Key of the first property added from the UI; the next ones are `prop_2`, `prop_3`, ...
const FIRST_PROPERTY_KEY: &str = "owner";
const NEXT_PROPERTY_PREFIX: &str = "prop_";
const NEW_PROPERTY_VALUE: &str = "'value'";

/// Adds a property with a placeholder value under a key not in use yet on `target`.
#[must_use]
pub(crate) fn add_custom_property(text: &str, target: PropertyTarget<'_>) -> Option<String> {
    let mut key = FIRST_PROPERTY_KEY.to_string();
    let mut n = 1;
    while !definitions(text, &target, &key)?.is_empty() {
        n += 1;
        key = format!("{NEXT_PROPERTY_PREFIX}{n}");
    }
    set_custom_property(text, target, &key, Some(NEW_PROPERTY_VALUE))
}

/// Renames the custom property `old` of `target` to `new` everywhere it is defined.
///
/// Returns `None` when `old` does not exist, or `new` is empty, native (`note`, `pk`, ...) or
/// already in use.
#[must_use]
pub(crate) fn rename_custom_property(
    text: &str,
    target: PropertyTarget<'_>,
    old: &str,
    new: &str,
) -> Option<String> {
    let new = new.trim();
    let native = target
        .native_keys()
        .iter()
        .any(|k| k.eq_ignore_ascii_case(new));
    let same = old.eq_ignore_ascii_case(new);
    if new.is_empty() || native || (!same && !definitions(text, &target, new)?.is_empty()) {
        return None;
    }
    let keys = definitions(text, &target, old)?;
    if keys.is_empty() {
        return None;
    }
    let edits = keys.iter().map(|t| (range(t), key_literal(new))).collect();
    Some(apply(text, edits))
}
