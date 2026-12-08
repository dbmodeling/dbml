/**
 * Markdown mínimo e seguro das respostas do agente ACP. Todo texto passa por `escapeHtml` antes de
 * qualquer marcação; links viram texto sublinhado (sem `href`) para não abrir vetor de XSS.
 */

const CODE_FENCE = '```';
const HORIZONTAL_RULES: readonly string[] = ['---', '***'];
const HEADING_RE = /^#{1,4}\s+(.+)$/;
const BULLET_RE = /^[*-]\s+(.+)$/;

const CODE_BLOCK_OPEN =
  '<pre style="margin:4px 0;padding:8px;border-radius:6px;background:var(--sidebar);border:1px solid var(--edge-soft);font-family:var(--font-mono);font-size:11px;overflow-x:auto;white-space:pre-wrap;">';
const CODE_BLOCK_CLOSE = '</pre>';
const BLANK_LINE_HTML = '<div style="height:4px;"></div>';
const RULE_HTML = '<hr style="border:none;border-top:1px solid var(--edge-soft);margin:6px 0;" />';
const HEADING_OPEN = '<div style="padding-top:6px;font-size:13px;font-weight:600;color:var(--text);">';
const BULLET_OPEN =
  '<div style="display:flex;align-items:flex-start;gap:6px;padding-left:4px;"><span style="width:4px;height:4px;border-radius:999px;background:var(--text-faint);margin-top:7px;flex:0 0 auto;"></span><div style="flex:1 1 auto;min-width:0;">';
const BULLET_CLOSE = '</div></div>';
const LINE_OPEN = '<div>';
const DIV_CLOSE = '</div>';

export class AgentMarkdownRenderer {
  /** Escapa `& < > "` (o suficiente para texto e valores de atributo entre aspas duplas). */
  public static escapeHtml(raw: string): string {
    return raw
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  /** Marcação inline (código, negrito, link sem `href`, itálico) sobre texto **já escapado**. */
  public static renderInline(escaped: string): string {
    return escaped
      .replace(
        /`([^`]+)`/g,
        '<code style="font-family:var(--font-mono);color:var(--accent);background:var(--hover);padding:1px 4px;border-radius:4px;font-size:11px;">$1</code>'
      )
      .replace(/\*\*([^*]+)\*\*/g, '<strong style="font-weight:600;color:var(--text);">$1</strong>')
      .replace(
        /\[([^\]]+)\]\(([^)]+)\)/g,
        '<span style="color:var(--accent);text-decoration:underline;">$1</span>'
      )
      .replace(/(^|[^*])\*([^*]+)\*/g, '$1<em>$2</em>');
  }

  /** Texto escapado e com marcação inline. */
  public static renderInlineText(raw: string): string {
    return AgentMarkdownRenderer.renderInline(AgentMarkdownRenderer.escapeHtml(raw));
  }

  /** Blocos: cercas de código, linhas em branco, réguas, títulos, listas e parágrafos. */
  public static render(raw: string): string {
    const out: string[] = [];
    let inCode = false;
    let codeLines: string[] = [];

    for (const line of raw.split('\n')) {
      const trimmed = line.trim();
      if (trimmed.startsWith(CODE_FENCE)) {
        if (inCode) {
          out.push(AgentMarkdownRenderer.codeBlock(codeLines));
          codeLines = [];
        }
        inCode = !inCode;
        continue;
      }
      if (inCode) {
        codeLines.push(line);
        continue;
      }
      out.push(AgentMarkdownRenderer.renderLine(line, trimmed));
    }

    if (inCode && codeLines.length > 0) {
      out.push(AgentMarkdownRenderer.codeBlock(codeLines));
    }
    return out.join('');
  }

  private static codeBlock(lines: string[]): string {
    return `${CODE_BLOCK_OPEN}${AgentMarkdownRenderer.escapeHtml(lines.join('\n'))}${CODE_BLOCK_CLOSE}`;
  }

  private static renderLine(line: string, trimmed: string): string {
    if (!trimmed) return BLANK_LINE_HTML;
    if (HORIZONTAL_RULES.includes(trimmed)) return RULE_HTML;
    const headingMatch = trimmed.match(HEADING_RE);
    if (headingMatch) {
      return `${HEADING_OPEN}${AgentMarkdownRenderer.renderInlineText(headingMatch[1])}${DIV_CLOSE}`;
    }
    const bulletMatch = trimmed.match(BULLET_RE);
    if (bulletMatch) {
      return `${BULLET_OPEN}${AgentMarkdownRenderer.renderInlineText(bulletMatch[1])}${BULLET_CLOSE}`;
    }
    return `${LINE_OPEN}${AgentMarkdownRenderer.renderInlineText(line)}${DIV_CLOSE}`;
  }
}
