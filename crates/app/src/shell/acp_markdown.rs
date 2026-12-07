//! Lightweight native GPUI Markdown renderer for ACP Agent Panel assistant messages.

use std::ops::Range;

use gpui_kit::*;

use crate::glass::{FONT_MONO, Glass};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InlineKind {
    Bold,
    Italic,
    Code,
    Link,
}

/// Parses inline Markdown (`**bold**`, `*italic*`, `` `code` ``, `[label](url)`)
/// into plain display text plus UTF-8 byte ranges for [`StyledText`].
fn parse_inline(input: &str) -> (String, Vec<(Range<usize>, InlineKind)>) {
    let mut out = String::with_capacity(input.len());
    let mut spans = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        // Inline code: `...`
        if bytes[i] == b'`'
            && let Some(rel_end) = input[i + 1..].find('`')
        {
            let content = &input[i + 1..i + 1 + rel_end];
            if !content.is_empty() {
                let start = out.len();
                out.push_str(content);
                spans.push((start..out.len(), InlineKind::Code));
                i += rel_end + 2;
                continue;
            }
        }

        // Bold: **...**
        if i + 1 < len
            && bytes[i] == b'*'
            && bytes[i + 1] == b'*'
            && let Some(rel_end) = input[i + 2..].find("**")
        {
            let content = &input[i + 2..i + 2 + rel_end];
            if !content.is_empty() {
                let start = out.len();
                // Strip nested backticks inside bold while keeping readable text.
                let cleaned = content.replace('`', "");
                out.push_str(&cleaned);
                spans.push((start..out.len(), InlineKind::Bold));
                i += rel_end + 4;
                continue;
            }
        }

        // Markdown link: [label](url) -> render clean label in accent color.
        if bytes[i] == b'['
            && let Some(close_bracket) = input[i + 1..].find("](")
        {
            let label_end = i + 1 + close_bracket;
            let url_start = label_end + 2;
            if let Some(close_paren) = input[url_start..].find(')') {
                let label = &input[i + 1..label_end];
                if !label.is_empty() {
                    let start = out.len();
                    out.push_str(label);
                    spans.push((start..out.len(), InlineKind::Link));
                    i = url_start + close_paren + 1;
                    continue;
                }
            }
        }

        // Italic: *...* (single asterisk, not followed by space).
        if bytes[i] == b'*'
            && i + 1 < len
            && bytes[i + 1] != b' '
            && bytes[i + 1] != b'*'
            && let Some(rel_end) = input[i + 1..].find('*')
        {
            let content = &input[i + 1..i + 1 + rel_end];
            if !content.is_empty() && !content.ends_with(' ') {
                let start = out.len();
                out.push_str(content);
                spans.push((start..out.len(), InlineKind::Italic));
                i += rel_end + 2;
                continue;
            }
        }

        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    (out, spans)
}

fn render_inline(input: &str, g: &Glass) -> StyledText {
    let (plain, spans) = parse_inline(input);
    let highlights: Vec<(Range<usize>, HighlightStyle)> = spans
        .into_iter()
        .map(|(range, kind)| {
            let style = match kind {
                InlineKind::Bold => HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    color: Some(g.text),
                    ..Default::default()
                },
                InlineKind::Italic => HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
                InlineKind::Code => HighlightStyle {
                    color: Some(g.accent),
                    background_color: Some(g.hover),
                    ..Default::default()
                },
                InlineKind::Link => HighlightStyle {
                    color: Some(g.accent),
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(g.accent.opacity(0.6)),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            };
            (range, style)
        })
        .collect();

    StyledText::new(plain).with_highlights(highlights)
}

/// Renders Markdown prose from an ACP assistant message into native GPUI elements.
pub(super) fn render_markdown(raw: &str, g: &Glass) -> AnyElement {
    let mut blocks = div().flex().flex_col().gap(px(6.));
    let mut in_code_block = false;
    let mut code_lines: Vec<&str> = Vec::new();
    let mut para_lines: Vec<&str> = Vec::new();

    let flush_para = |container: Div, lines: &mut Vec<&str>| -> Div {
        if lines.is_empty() {
            return container;
        }
        let joined = lines.join("\n");
        lines.clear();
        container.child(
            div()
                .text_xs()
                .line_height(relative(1.5))
                .text_color(g.text)
                .child(render_inline(&joined, g)),
        )
    };

    for line in raw.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with("```") {
            blocks = flush_para(blocks, &mut para_lines);
            if in_code_block {
                let code_text = code_lines.join("\n");
                code_lines.clear();
                in_code_block = false;
                blocks = blocks.child(
                    div()
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(g.sidebar)
                        .border_1()
                        .border_color(g.edge_soft)
                        .font_family(FONT_MONO)
                        .text_xs()
                        .text_color(g.text)
                        .child(code_text),
                );
            } else {
                in_code_block = true;
            }
            continue;
        }

        if in_code_block {
            code_lines.push(line);
            continue;
        }

        if trimmed.is_empty() {
            blocks = flush_para(blocks, &mut para_lines);
            continue;
        }

        // Horizontal rule: --- or ***
        if trimmed == "---" || trimmed == "***" {
            blocks = flush_para(blocks, &mut para_lines);
            blocks = blocks.child(div().my(px(4.)).h(px(1.)).w_full().bg(g.edge_soft));
            continue;
        }

        // Headings: #, ##, ###, ####
        if let Some(rest) = trimmed
            .strip_prefix("#### ")
            .or_else(|| trimmed.strip_prefix("### "))
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            blocks = flush_para(blocks, &mut para_lines);
            blocks = blocks.child(
                div()
                    .pt(px(6.))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(g.text)
                    .child(render_inline(rest, g)),
            );
            continue;
        }

        // Bullet list item: `* ...` or `- ...`
        if let Some(rest) = trimmed
            .strip_prefix("* ")
            .or_else(|| trimmed.strip_prefix("- "))
        {
            blocks = flush_para(blocks, &mut para_lines);
            blocks = blocks.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .pl(px(4.))
                    .child(
                        div()
                            .pt(px(6.))
                            .child(div().size(px(4.)).rounded_full().bg(g.text_faint)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .line_height(relative(1.5))
                            .text_color(g.text)
                            .child(render_inline(rest, g)),
                    ),
            );
            continue;
        }

        para_lines.push(line);
    }

    if in_code_block && !code_lines.is_empty() {
        let code_text = code_lines.join("\n");
        blocks = blocks.child(
            div()
                .p(px(8.))
                .rounded(px(6.))
                .bg(g.sidebar)
                .border_1()
                .border_color(g.edge_soft)
                .font_family(FONT_MONO)
                .text_xs()
                .text_color(g.text)
                .child(code_text),
        );
    }
    blocks = flush_para(blocks, &mut para_lines);

    blocks.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{InlineKind, parse_inline};

    #[test]
    fn parses_bold_code_and_links_cleanly() {
        let (plain, spans) =
            parse_inline("**Stale header:** [Line 1](file:///tmp/a.dbml#L1) says `// old`");
        assert_eq!(plain, "Stale header: Line 1 says // old");
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].1, InlineKind::Bold);
        assert_eq!(&plain[spans[0].0.clone()], "Stale header:");
        assert_eq!(spans[1].1, InlineKind::Link);
        assert_eq!(&plain[spans[1].0.clone()], "Line 1");
        assert_eq!(spans[2].1, InlineKind::Code);
        assert_eq!(&plain[spans[2].0.clone()], "// old");
    }
}
