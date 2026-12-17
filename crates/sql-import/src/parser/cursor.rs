//! Token cursor and the small helpers shared by every statement parser.

use super::{PResult, ParseError};
use crate::lexer::{Token, TokenKind};
use crate::model::{Name, Text};
use std::borrow::Cow;

pub(super) struct Cursor<'t, 'a> {
    pub(super) toks: &'t [Token<'a>],
    pub(super) i: usize,
}

impl<'t, 'a> Cursor<'t, 'a> {
    pub(super) fn new(toks: &'t [Token<'a>]) -> Self {
        Self { toks, i: 0 }
    }

    pub(super) fn peek(&self) -> Option<&'t Token<'a>> {
        self.toks.get(self.i)
    }

    pub(super) fn peek_at(&self, n: usize) -> Option<&'t Token<'a>> {
        self.toks.get(self.i + n)
    }

    pub(super) fn bump(&mut self) -> Option<&'t Token<'a>> {
        let t = self.toks.get(self.i)?;
        self.i += 1;
        Some(t)
    }

    pub(super) fn at_kw(&self, kw: &str) -> bool {
        self.peek().is_some_and(|t| t.is_kw(kw))
    }

    pub(super) fn at_kw_n(&self, n: usize, kw: &str) -> bool {
        self.peek_at(n).is_some_and(|t| t.is_kw(kw))
    }

    pub(super) fn eat_kw(&mut self, kw: &str) -> bool {
        let hit = self.at_kw(kw);
        if hit {
            self.i += 1;
        }
        hit
    }

    pub(super) fn at_punct(&self, c: char) -> bool {
        self.peek()
            .is_some_and(|t| matches!(t.kind, TokenKind::Punct(p) if p == c))
    }

    pub(super) fn eat_punct(&mut self, c: char) -> bool {
        let hit = self.at_punct(c);
        if hit {
            self.i += 1;
        }
        hit
    }

    /// Position of the next token, or of the last one when the statement ended early.
    pub(super) fn pos(&self) -> (u32, u32) {
        self.peek()
            .or_else(|| self.toks.last())
            .map_or((1, 1), |t| (t.line, t.col))
    }

    pub(super) fn fail<T>(&self, message: impl Into<String>) -> PResult<T> {
        let (line, col) = self.pos();
        Err(ParseError {
            line,
            col,
            message: message.into(),
        })
    }

    pub(super) fn ident(&mut self) -> PResult<Text<'a>> {
        match self.peek().and_then(|t| text_of(t)) {
            Some(text) => {
                self.i += 1;
                Ok(text)
            }
            None => self.fail("expected an identifier"),
        }
    }

    /// `a`, `a.b` or `a.b.c`; the catalog part of a three-part name is discarded.
    pub(super) fn path(&mut self) -> PResult<Vec<Text<'a>>> {
        let mut parts = vec![self.ident()?];
        while self.at_punct('.') {
            self.i += 1;
            parts.push(self.ident()?);
        }
        Ok(parts)
    }

    pub(super) fn name(&mut self) -> PResult<Name<'a>> {
        Ok(name_from(self.path()?))
    }

    /// Consumes a parenthesised group starting at the current `(` and returns its inner tokens.
    /// The flag is `false` when the closing parenthesis is missing (truncated input); the inner
    /// tokens then run to the end of the statement.
    pub(super) fn balanced(&mut self) -> (&'t [Token<'a>], bool) {
        if !self.at_punct('(') {
            return (&[], true);
        }
        let start = self.i + 1;
        let mut depth = 0usize;
        for (j, t) in self.toks.iter().enumerate().skip(self.i) {
            match t.kind {
                TokenKind::Punct('(') => depth += 1,
                TokenKind::Punct(')') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let inner = self.toks.get(start..j).unwrap_or(&[]);
                        self.i = j + 1;
                        return (inner, true);
                    }
                }
                _ => {}
            }
        }
        let inner = self.toks.get(start..).unwrap_or(&[]);
        self.i = self.toks.len();
        (inner, false)
    }

    pub(super) fn skip_balanced(&mut self) {
        let _ = self.balanced();
    }

    pub(super) fn expect_kw(&mut self, kw: &str) -> PResult<()> {
        if self.eat_kw(kw) {
            Ok(())
        } else {
            self.fail(format!("expected `{}`", kw.to_ascii_uppercase()))
        }
    }

    pub(super) fn string(&mut self) -> Option<String> {
        if let Some(Token {
            kind: TokenKind::Str(s),
            ..
        }) = self.peek()
        {
            self.i += 1;
            Some(s.to_string())
        } else {
            None
        }
    }
}

pub(super) fn text_of<'a>(t: &Token<'a>) -> Option<Text<'a>> {
    match &t.kind {
        TokenKind::Ident(s) => Some(Cow::Borrowed(*s)),
        TokenKind::Quoted(q) => Some(q.clone()),
        _ => None,
    }
}

pub(super) fn name_from(mut parts: Vec<Text<'_>>) -> Name<'_> {
    let name = parts.pop().unwrap_or(Cow::Borrowed(""));
    let schema = parts.pop();
    Name { schema, name }
}

/// Splits `inner` on commas that are not nested in parentheses; empty items are dropped.
pub(super) fn split_commas<'t, 'a>(inner: &'t [Token<'a>]) -> Vec<&'t [Token<'a>]> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, t) in inner.iter().enumerate() {
        match t.kind {
            TokenKind::Punct('(') => depth += 1,
            TokenKind::Punct(')') => depth = depth.saturating_sub(1),
            TokenKind::Punct(',') if depth == 0 => {
                out.extend(inner.get(start..i).filter(|s| !s.is_empty()));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.extend(inner.get(start..).filter(|s| !s.is_empty()));
    out
}

// ---------------------------------------------------------------------------------------------
// Rendering tokens back to SQL text
// ---------------------------------------------------------------------------------------------

pub(super) fn is_wordlike(k: &TokenKind<'_>) -> bool {
    matches!(
        k,
        TokenKind::Ident(_)
            | TokenKind::Quoted(_)
            | TokenKind::Str(_)
            | TokenKind::Number(_)
            | TokenKind::DollarStr(_)
    )
}

pub(super) fn render(tokens: &[Token<'_>]) -> String {
    let mut out = String::new();
    let mut prev_word = false;
    for t in tokens {
        let word = is_wordlike(&t.kind);
        if word && prev_word {
            out.push(' ');
        }
        match &t.kind {
            TokenKind::Ident(s) | TokenKind::Number(s) => out.push_str(s),
            TokenKind::Quoted(q) => {
                out.push('"');
                out.push_str(&q.replace('"', "\"\""));
                out.push('"');
            }
            TokenKind::Str(s) => {
                out.push('\'');
                out.push_str(&s.replace('\'', "''"));
                out.push('\'');
            }
            TokenKind::DollarStr(s) => {
                out.push_str("$$");
                out.push_str(s);
                out.push_str("$$");
            }
            TokenKind::Punct(c) | TokenKind::Unknown(c) => out.push(*c),
            // Notes are comments: they never belong to an expression.
            TokenKind::Note(..) => {}
        }
        prev_word = word;
    }
    out
}
