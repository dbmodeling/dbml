#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Lossless lexer (`logos`) and error-recovering CST parser (`rowan`) for DBML.
//!
//! Invariant: `parse(text).syntax().text() == text` for any input.

mod lexer;
mod parser;

pub use lexer::lex;
pub use parser::{Parse, parse};

use rowan::Language;

/// Token and syntax-node kinds in the DBML concrete syntax tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u16)]
pub enum SyntaxKind {
    // Tokens
    /// Horizontal whitespace (` `, `\t`, `\r`).
    Whitespace,
    /// Line feed (`\n`).
    Newline,
    /// Single-line comment (`// ...`).
    Comment,
    /// Identifier (`[A-Za-z_][A-Za-z0-9_]*`).
    Ident,
    /// Quoted string literal (`"..."`, `'...'`, or `` `...` ``).
    Str,
    /// Numeric literal.
    Number,
    /// Opening brace `{`.
    LBrace,
    /// Closing brace `}`.
    RBrace,
    /// Opening bracket `[`.
    LBracket,
    /// Closing bracket `]`.
    RBracket,
    /// Opening parenthesis `(`.
    LParen,
    /// Closing parenthesis `)`.
    RParen,
    /// Comma `,`.
    Comma,
    /// Colon `:`.
    Colon,
    /// Any unrecognized character sequence preserved for lossless recovery.
    Other,
    // Composite CST nodes
    /// Root CST node wrapping the entire document.
    Root,
    /// `Table name { ... }` node.
    Table,
    /// `TableGroup name { ... }` node.
    TableGroup,
    /// Top-level `Ref ...` node.
    Ref,
    /// Column declaration line inside a `Table`.
    Column,
    /// Nested `{ ... }` block.
    Block,
    /// Unparsed/unexpected token sequence preserved losslessly.
    Error,
    /// `Enum [schema.]name { ... }` node.
    Enum,
    /// `indexes { ... }` block inside a `Table`.
    Indexes,
    /// `Note: '...'` or `Note { ... }` node.
    Note,
    /// `Project [name] { ... }` node.
    Project,
    /// Tilde `~` token for `TablePartial` injection.
    Tilde,
    /// Directed lineage arrow token (`->` or `<-`).
    Arrow,
    /// Hex color literal (`#rgb`, `#rrggbb`, or `#rrggbbaa`).
    Color,
    /// `TablePartial name [settings] { ... }` node.
    TablePartial,
    /// Partial injection line (`~name`) inside a `Table`.
    Injection,
    /// `records ... { ... }` node (top-level or nested in `Table`).
    Records,
    /// Single data row inside a `Records` block.
    RecordRow,
    /// Top-level `Dep` declaration (short or block form).
    Dep,
    /// Single lineage edge (`a -> b` or `a <- b`) inside a `Dep` block.
    DepEdge,
    /// Top-level `Metadata <Kind> <target> { ... }` block.
    Metadata,
    /// Top-level `DiagramView <name> { ... }` block (DBML April 2026).
    DiagramView,
}

impl SyntaxKind {
    /// Returns `true` for trivia tokens (`Whitespace`, `Newline`, `Comment`).
    #[must_use]
    pub fn is_trivia(self) -> bool {
        matches!(self, Self::Whitespace | Self::Newline | Self::Comment)
    }
}

/// `rowan::Language` marker type for DBML CSTs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DbmlLang {}

impl Language for DbmlLang {
    type Kind = SyntaxKind;
    fn kind_from_raw(raw: rowan::SyntaxKind) -> SyntaxKind {
        match raw.0 {
            0 => SyntaxKind::Whitespace,
            1 => SyntaxKind::Newline,
            2 => SyntaxKind::Comment,
            3 => SyntaxKind::Ident,
            4 => SyntaxKind::Str,
            5 => SyntaxKind::Number,
            6 => SyntaxKind::LBrace,
            7 => SyntaxKind::RBrace,
            8 => SyntaxKind::LBracket,
            9 => SyntaxKind::RBracket,
            10 => SyntaxKind::LParen,
            11 => SyntaxKind::RParen,
            12 => SyntaxKind::Comma,
            13 => SyntaxKind::Colon,
            14 => SyntaxKind::Other,
            15 => SyntaxKind::Root,
            16 => SyntaxKind::Table,
            17 => SyntaxKind::TableGroup,
            18 => SyntaxKind::Ref,
            19 => SyntaxKind::Column,
            20 => SyntaxKind::Block,
            21 => SyntaxKind::Error,
            22 => SyntaxKind::Enum,
            23 => SyntaxKind::Indexes,
            24 => SyntaxKind::Note,
            25 => SyntaxKind::Project,
            26 => SyntaxKind::Tilde,
            27 => SyntaxKind::Arrow,
            28 => SyntaxKind::Color,
            29 => SyntaxKind::TablePartial,
            30 => SyntaxKind::Injection,
            31 => SyntaxKind::Records,
            32 => SyntaxKind::RecordRow,
            33 => SyntaxKind::Dep,
            34 => SyntaxKind::DepEdge,
            35 => SyntaxKind::Metadata,
            36 => SyntaxKind::DiagramView,
            #[expect(
                clippy::panic,
                reason = "rowan::Language::kind_from_raw requires infallible conversion for known SyntaxKind discriminants"
            )]
            other => panic!("invalid SyntaxKind raw discriminant: {other}"),
        }
    }
    fn kind_to_raw(kind: SyntaxKind) -> rowan::SyntaxKind {
        rowan::SyntaxKind(kind as u16)
    }
}

/// Typed `rowan::SyntaxNode` for [`DbmlLang`].
pub type SyntaxNode = rowan::SyntaxNode<DbmlLang>;
/// Typed `rowan::SyntaxToken` for [`DbmlLang`].
pub type SyntaxToken = rowan::SyntaxToken<DbmlLang>;

/// Strips surrounding DBML quotes (`"`, `'`, or `` ` ``) from an identifier or literal.
#[must_use]
pub fn unquote(s: &str) -> &str {
    if let Some(inner) = s.strip_prefix("'''").and_then(|t| t.strip_suffix("'''")) {
        return inner;
    }
    // Só o par de fora: as aspas de dentro são do conteúdo, como em `status = 'a'`.
    for quote in ['"', '\'', '`'] {
        if let Some(inner) = s.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)) {
            return inner;
        }
    }
    // Literal ainda aberto, no meio da digitação: nenhuma aspa, salvo as escapadas, o fecha.
    for quote in ['"', '\'', '`'] {
        if let Some(inner) = s.strip_prefix(quote).filter(|t| !closes(t, quote)) {
            return inner;
        }
    }
    s
}

/// Whether `text` has a `quote` that is not escaped by a backslash.
fn closes(text: &str, quote: char) -> bool {
    let mut escaped = false;
    text.chars().any(|c| {
        let closing = c == quote && !escaped;
        escaped = c == '\\' && !escaped;
        closing
    })
}

/// Unquotes and unescapes a DBML string literal (`'...'`, `"..."`, `` `...` ``, or `'''...'''`).
///
/// Recognizes `\'`, `\"`, `` \` ``, `\\`, `\n`, `\r`, `\t`, `\b`, `\f`, `\v`, and `\0`.
#[must_use]
pub fn unescape_string(s: &str) -> String {
    let inner = if let Some(t) = s.strip_prefix("'''").and_then(|t| t.strip_suffix("'''")) {
        t
    } else if s.len() >= 2
        && ((s.starts_with('\'') && s.ends_with('\''))
            || (s.starts_with('"') && s.ends_with('"'))
            || (s.starts_with('`') && s.ends_with('`')))
    {
        &s[1..s.len() - 1]
    } else {
        unquote(s)
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\'') => out.push('\''),
                Some('"') => out.push('"'),
                Some('`') => out.push('`'),
                Some('\\') | None => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('b') => out.push('\u{0008}'),
                Some('f') => out.push('\u{000C}'),
                Some('v') => out.push('\u{000B}'),
                Some('0') => out.push('\0'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Collects direct non-trivia child tokens of `node`.
#[must_use]
pub fn child_tokens(node: &SyntaxNode) -> Vec<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia())
        .collect()
}

/// Collects all non-trivia descendant tokens of `node` in source order.
#[must_use]
pub fn descendant_tokens(node: &SyntaxNode) -> Vec<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia())
        .collect()
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn lossless_recovery_on_unterminated_and_degenerate_inputs() {
        let deep_braces = "{".repeat(512) + "Table x { id int }" + &"}".repeat(512);
        let samples = [
            "",
            "\u{FEFF}Table a { id int [pk] }",
            "Table \"unterminated",
            "Table a { col varchar [note: 'unterminated",
            "Table a { /* unterminated block comment",
            "Table a { col int [pk, , , ]",
            "Ref: >>>>>> <<<<<< ----",
            "Enum e { '' \"\" `` }",
            deep_braces.as_str(),
        ];
        for src in samples {
            let parsed = parse(src);
            assert_eq!(parsed.syntax().text().to_string(), src);
        }
    }
}
