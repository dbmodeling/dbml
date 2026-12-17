//! Linhas lógicas de um nó e o espaçamento canônico entre os tokens de cada uma.

use dbml_syntax::{SyntaxKind, SyntaxNode};
use rowan::{NodeOrToken, TextSize};

/// Caracteres que formam os operadores de relação (`<`, `>`, `-`, `<>`).
const REF_OP_CHARS: [char; 3] = ['<', '>', '-'];
/// Marcador de cardinalidade opcional nos operadores de `Ref` (`?>`, `>?`, `<?`, `?<`, `-?`, `?-`, `<>?`).
const REF_OPTIONAL_CHAR: char = '?';
/// Separador de nome qualificado (`schema.tabela`, `tabela.coluna`).
const DOT: &str = ".";
/// Início de comentário de linha.
const LINE_COMMENT: &str = "//";
/// Setting de coluna que leva um operador de relação (`[ref: > users.id]`).
const REF_SETTING: &str = "ref";

/// Token sem trivia, com o que o cerca no texto original.
struct Tok {
    kind: SyntaxKind,
    text: String,
    /// Havia espaço em branco antes dele na mesma linha.
    space: bool,
    /// É operador de relação ou seta de `Dep`: leva um espaço de cada lado.
    op: bool,
    parent: Option<SyntaxNode>,
    start: TextSize,
}

impl Tok {
    fn is(&self, kind: SyntaxKind) -> bool {
        self.kind == kind
    }
}

/// Uma linha do texto original (os tokens entre dois `\n`).
#[derive(Default)]
pub(super) struct Line {
    toks: Vec<Tok>,
}

/// Células de uma coluna de tabela, prontas para alinhar.
pub(super) struct Cells {
    pub(super) name: String,
    pub(super) ty: String,
    settings: Option<String>,
    comment: Option<String>,
}

impl Cells {
    /// Nome e tipo preenchidos até as larguras do grupo; sem espaço no fim da linha.
    pub(super) fn render(&self, name_w: usize, ty_w: usize) -> String {
        let mut s = pad(&self.name, name_w);
        s.push(' ');
        match &self.settings {
            Some(set) => {
                s.push_str(&pad(&self.ty, ty_w));
                s.push(' ');
                s.push_str(set);
            }
            None => s.push_str(&self.ty),
        }
        if let Some(c) = &self.comment {
            s.push(' ');
            s.push_str(c);
        }
        s
    }
}

fn pad(s: &str, w: usize) -> String {
    let missing = w.saturating_sub(s.chars().count());
    format!("{s}{}", " ".repeat(missing))
}

impl Line {
    /// Quebra os tokens de `node` nas linhas do texto original.
    pub(super) fn split(node: &SyntaxNode) -> Vec<Line> {
        let mut lines = vec![Line::default()];
        let mut space = false;
        for t in node
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
        {
            match t.kind() {
                SyntaxKind::Newline => {
                    lines.push(Line::default());
                    space = false;
                }
                SyntaxKind::Whitespace => space = true,
                kind => {
                    if let Some(line) = lines.last_mut() {
                        line.push(Tok {
                            kind,
                            text: t.text().to_string(),
                            space,
                            op: false,
                            parent: t.parent(),
                            start: t.text_range().start(),
                        });
                    }
                    space = false;
                }
            }
        }
        lines
    }

    /// Junta `<`, `>`, `-` e `?` (em contexto de `Ref`) colados e marca os operadores de relação.
    fn push(&mut self, mut tok: Tok) {
        let in_ref = tok
            .parent
            .as_ref()
            .is_some_and(|p| p.kind() == SyntaxKind::Ref)
            || self.after_ref_setting();
        if tok.is(SyntaxKind::Other)
            && !tok.space
            && let Some(prev) = self.toks.last_mut()
            && prev.is(SyntaxKind::Other)
        {
            let merge_ref = (prev.op || in_ref)
                && is_optional_ref_op(&prev.text)
                && is_optional_ref_op(&tok.text);
            let merge_plain = is_ref_op(&prev.text) && is_ref_op(&tok.text);
            if merge_ref || merge_plain {
                prev.text.push_str(&tok.text);
                return;
            }
        }
        tok.op = tok.is(SyntaxKind::Arrow)
            || (tok.is(SyntaxKind::Other) && in_ref && is_optional_ref_op(&tok.text));
        self.toks.push(tok);
    }

    /// Os dois últimos tokens são `ref:`.
    fn after_ref_setting(&self) -> bool {
        match self.toks.as_slice() {
            [.., name, colon] => {
                colon.is(SyntaxKind::Colon) && name.text.eq_ignore_ascii_case(REF_SETTING)
            }
            _ => false,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.toks.is_empty()
    }

    pub(super) fn starts_with_close(&self) -> bool {
        self.toks.first().is_some_and(|t| t.is(SyntaxKind::RBrace))
    }

    pub(super) fn ends_with_open(&self) -> bool {
        self.toks
            .iter()
            .rev()
            .find(|t| !t.is(SyntaxKind::Comment))
            .is_some_and(|t| t.is(SyntaxKind::LBrace))
    }

    pub(super) fn is_comment_only(&self) -> bool {
        self.toks.iter().all(|t| t.is(SyntaxKind::Comment))
    }

    fn count(&self, kind: SyntaxKind) -> usize {
        self.toks.iter().filter(|t| t.is(kind)).count()
    }

    pub(super) fn opens(&self) -> usize {
        self.count(SyntaxKind::LBrace)
    }

    pub(super) fn closes(&self) -> usize {
        self.count(SyntaxKind::RBrace)
    }

    /// A linha inteira no estilo canônico, sem indentação.
    pub(super) fn render(&self) -> String {
        join(&self.toks, false)
    }

    /// Nome, tipo, settings e comentário de uma coluna de `Table`/`TablePartial` que
    /// ocupa a linha sozinha; `None` se a linha não tiver essa forma.
    pub(super) fn cells(&self) -> Option<Cells> {
        let first = self.toks.first()?;
        let col = first.parent.as_ref()?;
        let owner = col.parent()?.kind();
        if col.kind() != SyntaxKind::Column
            || !matches!(owner, SyntaxKind::Table | SyntaxKind::TablePartial)
            || dbml_syntax::descendant_tokens(col)
                .first()
                .is_none_or(|t| t.text_range().start() != first.start)
            || self
                .toks
                .iter()
                .any(|t| t.parent.as_ref() != Some(col) || t.text.contains('\n'))
        {
            return None;
        }
        let code_end = self
            .toks
            .iter()
            .position(|t| t.is(SyntaxKind::Comment))
            .unwrap_or(self.toks.len());
        let (code, comments) = self.toks.split_at(code_end);
        if comments.iter().any(|t| !t.is(SyntaxKind::Comment)) {
            return None;
        }
        let settings_at = (1..code.len()).find(|&i| {
            code[i].is(SyntaxKind::LBracket)
                && !code.get(i + 1).is_some_and(|t| t.is(SyntaxKind::RBracket))
        });
        let (ty, settings) = match settings_at {
            Some(i) if closes_at_end(&code[i..]) => (&code[1..i], Some(join(&code[i..], false))),
            Some(_) => return None,
            None => (&code[1..], None),
        };
        if ty.is_empty() {
            return None;
        }
        Some(Cells {
            name: first.text.clone(),
            ty: join(ty, true),
            settings,
            comment: (!comments.is_empty()).then(|| join(comments, false)),
        })
    }
}

/// `[` ... `]` cobre todos os tokens, sem nada depois do `]` que fecha o primeiro `[`.
fn closes_at_end(toks: &[Tok]) -> bool {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            SyntaxKind::LBracket => depth += 1,
            SyntaxKind::RBracket => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1 == toks.len();
                }
            }
            _ => {}
        }
    }
    false
}

fn is_ref_op_char(c: char) -> bool {
    REF_OP_CHARS.contains(&c)
}

fn is_ref_op(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_ref_op_char)
}

fn is_optional_ref_op(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| is_ref_op_char(c) || c == REF_OPTIONAL_CHAR)
}

/// Junta os tokens; com `preserve`, só reduz o espaço original a um.
fn join(toks: &[Tok], preserve: bool) -> String {
    let mut s = String::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && spaced(&toks[i - 1], t, toks.get(i + 1), preserve) {
            s.push(' ');
        }
        s.push_str(&t.text);
    }
    s
}

/// Se vai um espaço entre `prev` e `next` (`after` é o token depois de `next`).
fn spaced(prev: &Tok, next: &Tok, after: Option<&Tok>, preserve: bool) -> bool {
    use SyntaxKind::{Colon, Comma, LBrace, LBracket, LParen, RBrace, RBracket, RParen, Tilde};
    if next.is(SyntaxKind::Comment) && next.text.starts_with(LINE_COMMENT) {
        return true;
    }
    if preserve {
        return next.space;
    }
    if prev.is(Comma) {
        return !matches!(next.kind, RBracket | RParen) || next.space;
    }
    if matches!(next.kind, Comma | RBracket | RParen | Colon)
        || matches!(prev.kind, LBracket | LParen | Tilde)
        || prev.text == DOT
        || next.text == DOT
    {
        return false;
    }
    if prev.is(LBrace) && next.is(RBrace) {
        return next.space;
    }
    if prev.is(Colon) || prev.op || next.op || prev.is(LBrace) || next.is(LBrace) {
        return true;
    }
    if next.is(RBrace) {
        return true;
    }
    if next.is(LBracket) {
        // `text[]` (array) fica colado; settings `[...]` levam um espaço antes
        return !after.is_some_and(|t| t.is(RBracket)) || next.space;
    }
    next.space
}
