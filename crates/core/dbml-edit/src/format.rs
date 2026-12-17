//! Formatador DBML sobre a CST do `dbml-syntax`.
//!
//! Estilo único: um espaço entre palavras, `, ` e `: ` nos settings, espaços em volta
//! dos operadores de `Ref`, colunas alinhadas dentro da tabela e uma linha em branco
//! entre blocos de topo. Só o espaço em branco entre os tokens muda: comentários,
//! strings e expressões entre crases saem como entraram. Texto com erro de sintaxe
//! volta sem mudança.

mod check;
mod line;
#[cfg(test)]
mod tests;

use dbml_syntax::{SyntaxKind, SyntaxNode, parse};
use line::{Cells, Line};
use rowan::NodeOrToken;

/// Indentação de um nível de bloco.
const INDENT: &str = "  ";
/// Marca de ordem de bytes que o arquivo pode trazer no início.
const BOM: char = '\u{feff}';

/// O que veio antes no topo do documento, para decidir as linhas em branco.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Top {
    Start,
    Comment,
    Single,
    Block,
}

/// Formats a DBML document into the canonical style while preserving comments.
#[must_use]
pub(crate) fn format(text: &str) -> String {
    let root = parse(text).syntax();
    if check::has_syntax_error(&root) {
        return text.to_string();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut newlines = 0usize;
    let mut prev = Top::Start;
    for el in root.children_with_tokens() {
        match el {
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::Newline => newlines += 1,
                SyntaxKind::Comment => {
                    if newlines == 0
                        && prev != Top::Start
                        && let Some(last) = lines.last_mut()
                    {
                        // comentário no fim da linha do `}` anterior
                        last.push(' ');
                        last.push_str(t.text());
                    } else {
                        separate(&mut lines, prev, Top::Comment, newlines);
                        lines.push(t.text().to_string());
                        prev = Top::Comment;
                    }
                    newlines = 0;
                }
                _ => {}
            },
            NodeOrToken::Node(n) => {
                let kind = if n
                    .descendants_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::LBrace)
                {
                    Top::Block
                } else {
                    Top::Single
                };
                separate(&mut lines, prev, kind, newlines);
                lines.extend(node_lines(&n));
                prev = kind;
                newlines = 0;
            }
        }
    }
    let mut out = String::with_capacity(text.len());
    if text.starts_with(BOM) {
        out.push(BOM);
    }
    for l in &lines {
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// Põe no máximo uma linha em branco entre dois itens de topo; sempre uma em volta de blocos.
fn separate(lines: &mut Vec<String>, prev: Top, cur: Top, newlines: usize) {
    let blank = match prev {
        Top::Start => false,
        Top::Block => true,
        Top::Single => cur == Top::Block || newlines > 1,
        Top::Comment => newlines > 1,
    };
    if blank {
        lines.push(String::new());
    }
}

/// Uma linha já pronta para alinhar: texto livre ou colunas da tabela.
enum Out {
    Blank,
    Text { text: String, comment_only: bool },
    Column { indent: usize, cells: Cells },
}

/// Formata um nó de topo (e o que estiver aninhado nele) em linhas indentadas.
fn node_lines(node: &SyntaxNode) -> Vec<String> {
    let raw = Line::split(node);
    let mut outs: Vec<Out> = Vec::with_capacity(raw.len());
    let mut depth = 0usize;
    for (i, l) in raw.iter().enumerate() {
        if l.is_empty() {
            let after_open = raw[..i]
                .iter()
                .rev()
                .find(|n| !n.is_empty())
                .is_none_or(Line::ends_with_open);
            let before_close = raw[i + 1..]
                .iter()
                .find(|n| !n.is_empty())
                .is_none_or(Line::starts_with_close);
            if !after_open && !before_close && !matches!(outs.last(), Some(Out::Blank)) {
                outs.push(Out::Blank);
            }
            continue;
        }
        let indent = depth.saturating_sub(usize::from(l.starts_with_close()));
        depth = depth.saturating_add(l.opens()).saturating_sub(l.closes());
        outs.push(match l.cells() {
            Some(cells) => Out::Column { indent, cells },
            None => Out::Text {
                text: format!("{}{}", INDENT.repeat(indent), l.render()),
                comment_only: l.is_comment_only(),
            },
        });
    }
    align(&outs)
}

/// Alinha nome, tipo e settings das colunas seguidas (comentários de linha inteira não cortam).
fn align(outs: &[Out]) -> Vec<String> {
    let mut lines = Vec::with_capacity(outs.len());
    let mut i = 0;
    while i < outs.len() {
        let Out::Column { indent, .. } = &outs[i] else {
            lines.push(match &outs[i] {
                Out::Text { text, .. } => text.clone(),
                _ => String::new(),
            });
            i += 1;
            continue;
        };
        let end = outs[i..]
            .iter()
            .position(|o| match o {
                Out::Column { indent: d, .. } => d != indent,
                Out::Text { comment_only, .. } => !comment_only,
                Out::Blank => true,
            })
            .map_or(outs.len(), |p| i + p);
        let run: Vec<&Cells> = outs[i..end]
            .iter()
            .filter_map(|o| match o {
                Out::Column { cells, .. } => Some(cells),
                _ => None,
            })
            .collect();
        let name_w = run.iter().map(|c| width(&c.name)).max().unwrap_or(0);
        let ty_w = run.iter().map(|c| width(&c.ty)).max().unwrap_or(0);
        for o in &outs[i..end] {
            lines.push(match o {
                Out::Column { indent, cells } => {
                    format!("{}{}", INDENT.repeat(*indent), cells.render(name_w, ty_w))
                }
                Out::Text { text, .. } => text.clone(),
                Out::Blank => String::new(),
            });
        }
        i = end;
    }
    lines
}

/// Largura visível (em caracteres) de uma célula.
fn width(s: &str) -> usize {
    s.chars().count()
}

/// Troca a linha `line` (0-based) com a de cima (`up`) ou a de baixo. Retorna o
/// intervalo de bytes que cobre as duas linhas e o texto que o substitui.
#[must_use]
pub fn swap_lines(text: &str, line: usize, up: bool) -> Option<(std::ops::Range<usize>, String)> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let n = starts.len();
    let first = if up { line.checked_sub(1)? } else { line };
    if first + 1 >= n {
        return None;
    }
    let end_of = |l: usize| {
        if l + 1 < n {
            starts[l + 1] - 1
        } else {
            text.len()
        }
    };
    let (a, b) = (
        &text[starts[first]..end_of(first)],
        &text[starts[first + 1]..end_of(first + 1)],
    );
    Some((starts[first]..end_of(first + 1), format!("{b}\n{a}")))
}
