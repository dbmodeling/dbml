//! Erros de sintaxe que impedem a formatação: nesses casos o texto volta como está.

use dbml_syntax::{SyntaxKind, SyntaxNode};
use rowan::NodeOrToken;

/// Nós de topo que só existem na forma de bloco `cabeçalho { ... }`.
const BLOCK_ONLY: [SyntaxKind; 8] = [
    SyntaxKind::Table,
    SyntaxKind::TablePartial,
    SyntaxKind::TableGroup,
    SyntaxKind::Enum,
    SyntaxKind::Project,
    SyntaxKind::Metadata,
    SyntaxKind::DiagramView,
    SyntaxKind::Records,
];
/// Delimitadores de comentário de bloco.
const BLOCK_COMMENT_OPEN: &str = "/*";
const BLOCK_COMMENT_CLOSE: &str = "*/";
/// Delimitador de string de várias linhas.
const TRIPLE_QUOTE: &str = "'''";

/// `true` se o documento tem texto solto, bloco sem `{ }`, delimitador sem par,
/// string ou comentário de bloco sem fechamento.
pub(super) fn has_syntax_error(root: &SyntaxNode) -> bool {
    for el in root.children_with_tokens() {
        match el {
            NodeOrToken::Token(t) if !t.kind().is_trivia() => return true,
            NodeOrToken::Node(n) if BLOCK_ONLY.contains(&n.kind()) && !closed_block(&n) => {
                return true;
            }
            _ => {}
        }
    }
    let mut open: Vec<SyntaxKind> = Vec::new();
    for t in root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
    {
        let text = t.text();
        let bad = match t.kind() {
            SyntaxKind::LBrace | SyntaxKind::LBracket | SyntaxKind::LParen => {
                open.push(t.kind());
                false
            }
            SyntaxKind::RBrace => open.pop() != Some(SyntaxKind::LBrace),
            SyntaxKind::RBracket => open.pop() != Some(SyntaxKind::LBracket),
            SyntaxKind::RParen => open.pop() != Some(SyntaxKind::LParen),
            SyntaxKind::Str => !closed_string(text),
            SyntaxKind::Comment => {
                text.starts_with(BLOCK_COMMENT_OPEN)
                    && (text.len() < BLOCK_COMMENT_OPEN.len() + BLOCK_COMMENT_CLOSE.len()
                        || !text.ends_with(BLOCK_COMMENT_CLOSE))
            }
            _ => false,
        };
        if bad {
            return true;
        }
    }
    !open.is_empty()
}

/// O bloco abre `{` e termina em `}`.
fn closed_block(node: &SyntaxNode) -> bool {
    let toks = dbml_syntax::descendant_tokens(node);
    toks.iter().any(|t| t.kind() == SyntaxKind::LBrace)
        && toks.last().is_some_and(|t| t.kind() == SyntaxKind::RBrace)
}

/// A string termina na aspa que a abriu (sem contar aspas escapadas).
fn closed_string(s: &str) -> bool {
    if s.len() >= 2 * TRIPLE_QUOTE.len() && s.starts_with(TRIPLE_QUOTE) && s.ends_with(TRIPLE_QUOTE)
    {
        return true;
    }
    let mut chars = s.chars();
    let Some(quote) = chars.next() else {
        return false;
    };
    let rest = chars.as_str();
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return i + c.len_utf8() == rest.len();
        }
    }
    false
}
