/**
 * HTML do webview novo (ADR 0012): só `dbml-wasm.bundle.js` e `diagram.js`, sem o workbench do canvas-web.
 * Função pura: recebe URIs e nonce já resolvidos pelo host.
 */
import { WEBVIEW_APP_ROOT_ID, WEBVIEW_DIAGRAM_BASE_CSS, WEBVIEW_HTML_LANG, WEBVIEW_TITLE } from './constants.js';

export interface DiagramHtmlInput {
  nonce: string;
  /** `webview.cspSource`: origem dos recursos locais da extensão (estilos, fontes). */
  cspSource: string;
  /** Ausente nas views sem Wasm (agente): o script e o `wasm-unsafe-eval` da CSP saem juntos. */
  wasmScriptUri?: string;
  diagramScriptUri: string;
  /** CSS dos codicons empacotado localmente; omitido enquanto o pacote não está no `dist/`. */
  codiconStyleUri?: string;
  /** Idioma do VS Code (`vscode.env.language`) para `<html lang>`; o webview escolhe os textos por ele. */
  lang?: string;
}

export function buildDiagramHtml({
  nonce,
  cspSource,
  wasmScriptUri,
  diagramScriptUri,
  codiconStyleUri,
  lang = WEBVIEW_HTML_LANG,
}: DiagramHtmlInput): string {
  const csp = [
    "default-src 'none'",
    `img-src ${cspSource} data: blob:`,
    `style-src ${cspSource} 'unsafe-inline'`,
    `font-src ${cspSource}`,
    `script-src 'nonce-${nonce}'${wasmScriptUri ? " 'wasm-unsafe-eval'" : ''}`,
    `connect-src ${cspSource}`,
  ].join('; ');

  return `<!DOCTYPE html>
<html lang="${escapeAttr(lang)}">
<head>
  <meta charset="UTF-8">
  <meta http-equiv="Content-Security-Policy" content="${csp}">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>${WEBVIEW_TITLE}</title>
${codiconStyleUri ? `  <link rel="stylesheet" href="${codiconStyleUri}">\n` : ''}  <style>${WEBVIEW_DIAGRAM_BASE_CSS}</style>
</head>
<body>
  <div id="${WEBVIEW_APP_ROOT_ID}"></div>
${wasmScriptUri ? `  <script nonce="${nonce}" src="${wasmScriptUri}"></script>\n` : ''}  <script nonce="${nonce}" src="${diagramScriptUri}"></script>
</body>
</html>`;
}

/** O idioma vem do host, mas vai para um atributo HTML: só letras, dígitos e hífen passam. */
const LANG_FORBIDDEN_CHARS = /[^A-Za-z0-9-]/g;

function escapeAttr(value: string): string {
  return value.replace(LANG_FORBIDDEN_CHARS, '');
}
