use crate::{
    DbmlLang, SyntaxKind,
    SyntaxKind::{
        Arrow, Block, Column, Dep, DepEdge, DiagramView, Enum, Ident, Indexes, Injection, LBrace,
        Metadata, Newline, Note, Project, RBrace, RecordRow, Records, Ref, Root, Table, TableGroup,
        TablePartial, Tilde,
    },
    SyntaxNode, lex,
};
use rowan::GreenNodeBuilder;

/// Result of parsing a DBML source string into an immutable green tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parse {
    green: rowan::GreenNode,
}

impl Parse {
    /// Returns the typed root [`SyntaxNode`] for this parse result.
    #[must_use]
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }
}

struct Parser<'a> {
    toks: Vec<(SyntaxKind, &'a str)>,
    pos: usize,
    b: GreenNodeBuilder<'static>,
}

/// Lossless, error-recovering DBML parser that never fails or drops bytes.
#[must_use]
pub fn parse(text: &str) -> Parse {
    let mut p = Parser {
        toks: lex(text),
        pos: 0,
        b: GreenNodeBuilder::new(),
    };
    p.b.start_node(DbmlLang::kind_to_raw(Root));
    while p.pos < p.toks.len() {
        if p.at_kw("table") {
            p.table(Table);
        } else if p.at_kw("tablepartial") {
            p.table(TablePartial);
        } else if p.at_kw("tablegroup") {
            p.table(TableGroup);
        } else if p.at_kw("enum") {
            p.table(Enum);
        } else if p.at_kw("project") {
            p.table(Project);
        } else if p.at_kw("records") {
            p.records_node();
        } else if p.at_kw("dep") {
            p.dep_node();
        } else if p.at_kw("metadata") {
            p.table(Metadata);
        } else if p.at_kw("diagramview") {
            p.table(DiagramView);
        } else if p.at_kw("ref") {
            p.ref_node();
        } else if p.at_kw("note") {
            p.note_node();
        } else {
            p.bump();
        }
    }
    p.b.finish_node();
    Parse {
        green: p.b.finish(),
    }
}

use rowan::Language;

impl Parser<'_> {
    fn kind(&self) -> Option<SyntaxKind> {
        self.toks.get(self.pos).map(|t| t.0)
    }
    fn bump(&mut self) {
        let (k, s) = self.toks[self.pos];
        self.b.token(DbmlLang::kind_to_raw(k), s);
        self.pos += 1;
    }
    fn start(&mut self, k: SyntaxKind) {
        self.b.start_node(DbmlLang::kind_to_raw(k));
    }
    fn at_kw(&self, kw: &str) -> bool {
        matches!(self.toks.get(self.pos), Some((Ident, s)) if s.eq_ignore_ascii_case(kw))
    }

    /// `Ref [nome]: a.b > c.d` (forma curta) ou `Ref [nome] { a.b > c.d }` (forma em bloco).
    fn ref_node(&mut self) {
        if self.line_has(LBrace) {
            self.column_or_block_with(Some(Ref));
            return;
        }
        self.start(Ref);
        while let Some(k) = self.kind() {
            if k == Newline {
                break;
            }
            self.bump();
        }
        self.b.finish_node();
    }

    fn line_has(&self, target: SyntaxKind) -> bool {
        let mut i = self.pos;
        while let Some((k, _)) = self.toks.get(i) {
            if *k == target {
                return true;
            }
            if matches!(k, Newline | RBrace) {
                return false;
            }
            i += 1;
        }
        false
    }

    /// `records [schema.]table(cols) [example] { rows }` ou aninhado `records [(cols)] [example] { rows }`.
    fn records_node(&mut self) {
        self.start(Records);
        while let Some(k) = self.kind() {
            if k == LBrace {
                break;
            }
            if k == Newline {
                self.b.finish_node();
                return;
            }
            self.bump();
        }
        if self.kind().is_none() {
            self.b.finish_node();
            return;
        }
        self.bump(); // {
        loop {
            match self.kind() {
                None => break,
                Some(RBrace) => {
                    self.bump();
                    break;
                }
                Some(k) if k.is_trivia() => self.bump(),
                Some(_) => {
                    self.start(RecordRow);
                    while let Some(k) = self.kind() {
                        if matches!(k, Newline | RBrace) {
                            break;
                        }
                        self.bump();
                    }
                    self.b.finish_node();
                }
            }
        }
        self.b.finish_node();
    }

    /// `Dep: a -> b [settings]` (curta) ou `Dep [nome] [settings] { edges / settings }` (bloco).
    fn dep_node(&mut self) {
        if !self.line_has(LBrace) {
            self.start(Dep);
            while let Some(k) = self.kind() {
                if k == Newline {
                    break;
                }
                self.bump();
            }
            self.b.finish_node();
            return;
        }
        self.start(Dep);
        while let Some(k) = self.kind() {
            if k == LBrace {
                break;
            }
            self.bump();
        }
        if self.kind().is_none() {
            self.b.finish_node();
            return;
        }
        self.bump(); // {
        loop {
            match self.kind() {
                None => break,
                Some(RBrace) => {
                    self.bump();
                    break;
                }
                Some(k) if k.is_trivia() => self.bump(),
                Some(_) => {
                    let row_kind = if self.line_has(Arrow) {
                        DepEdge
                    } else {
                        Column
                    };
                    self.start(row_kind);
                    while let Some(k) = self.kind() {
                        if matches!(k, Newline | RBrace) {
                            break;
                        }
                        self.bump();
                    }
                    self.b.finish_node();
                }
            }
        }
        self.b.finish_node();
    }

    fn injection_line(&mut self) {
        self.start(Injection);
        while let Some(k) = self.kind() {
            if matches!(k, Newline | RBrace) {
                break;
            }
            self.bump();
        }
        self.b.finish_node();
    }

    /// `Table`/`TablePartial`/`TableGroup`/`Enum`/`Project`/`Metadata` nome [opções] { linhas }.
    fn table(&mut self, kind: SyntaxKind) {
        self.start(kind);
        // cabeçalho até `{` (ou fim de linha, se malformado)
        while let Some(k) = self.kind() {
            if k == LBrace {
                break;
            }
            if k == Newline {
                self.b.finish_node();
                return;
            }
            self.bump();
        }
        if self.kind().is_none() {
            self.b.finish_node();
            return;
        }
        self.bump(); // {
        loop {
            match self.kind() {
                None => break,
                Some(RBrace) => {
                    self.bump();
                    break;
                }
                Some(k) if k.is_trivia() => self.bump(),
                Some(Tilde) if kind == Table => self.injection_line(),
                Some(_) if kind == Table && self.at_kw("records") && self.line_has(LBrace) => {
                    self.records_node();
                }
                Some(_) => self.column_or_block(),
            }
        }
        self.b.finish_node();
    }

    fn note_node(&mut self) {
        self.column_or_block_with(Some(Note));
    }

    /// Uma "linha" dentro da tabela. Se contém `{` no nível 0 (ex.: `indexes {`),
    /// vira `Indexes`/`Note`/`Block` e consome até o `}` correspondente; senão é `Column`/`Note`.
    fn column_or_block(&mut self) {
        self.column_or_block_with(None);
    }

    fn column_or_block_with(&mut self, forced_kind: Option<SyntaxKind>) {
        let is_block = {
            let mut i = self.pos;
            let mut found = false;
            while let Some((k, _)) = self.toks.get(i) {
                match k {
                    Newline | RBrace => break,
                    LBrace => {
                        found = true;
                        break;
                    }
                    _ => i += 1,
                }
            }
            found
        };
        let node_kind = if let Some(k) = forced_kind {
            k
        } else if self.at_kw("note")
            && self.toks[self.pos + 1..]
                .iter()
                .find(|(k, _)| *k != SyntaxKind::Whitespace)
                .is_some_and(|(k, _)| matches!(k, SyntaxKind::Colon | LBrace))
        {
            Note
        } else if is_block && self.at_kw("indexes") {
            Indexes
        } else if is_block {
            Block
        } else {
            Column
        };
        self.start(node_kind);
        let mut depth = 0usize;
        while let Some(k) = self.kind() {
            match k {
                LBrace => depth += 1,
                RBrace | Newline if depth == 0 => break,
                RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        self.bump();
                        break;
                    }
                    self.bump();
                    continue;
                }
                _ => {}
            }
            self.bump();
        }
        self.b.finish_node();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn lossless_simple() {
        let src = "// c\nTable users {\n  id int [pk] // x\n  indexes {\n    id\n  }\n}\n";
        assert_eq!(parse(src).syntax().text().to_string(), src);
    }

    proptest! {
        #[test]
        fn lossless_any(s in "(?s).{0,200}") {
            prop_assert_eq!(parse(&s).syntax().text().to_string(), s);
        }

        #[test]
        fn lossless_dbmlish(s in "[Table{}\\[\\]a-z \\n/\"]{0,120}") {
            prop_assert_eq!(parse(&s).syntax().text().to_string(), s);
        }
    }
}
