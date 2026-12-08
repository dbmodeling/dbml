/**
 * HTML do webview novo (ADR 0012): só `dbml-wasm.bundle.js` e `diagram.js`, sem o workbench do canvas-web.
 * Função pura: recebe URIs e nonce já resolvidos pelo host.
 */
import { WEBVIEW_APP_ROOT_ID, WEBVIEW_DIAGRAM_BASE_CSS, WEBVIEW_HTML_LANG, WEBVIEW_TITLE } from './constants.js';

export interface DiagramHtmlInput {
  nonce: string;
  /** `webview.cspSource`: origem dos recursos locais da extensão (estilos, fontes). */
  cspSource: string;
  wasmScriptUri: string;
  diagramScriptUri: string;
  /** CSS dos codicons empacotado localmente; omitido enquanto o pacote não está no `dist/`. */
  codiconStyleUri?: string;
}

export function buildDiagramHtml({
  nonce,
  cspSource,
  wasmScriptUri,
  diagramScriptUri,
  codiconStyleUri,
}: DiagramHtmlInput): string {
  const csp = [
    "default-src 'none'",
    `img-src ${cspSource} data: blob:`,
    `style-src ${cspSource} 'unsafe-inline'`,
    `font-src ${cspSource}`,
    `script-src 'nonce-${nonce}' 'wasm-unsafe-eval'`,
    `connect-src ${cspSource}`,
  ].join('; ');

  return `<!DOCTYPE html>
<html lang="${WEBVIEW_HTML_LANG}">
<head>
  <meta charset="UTF-8">
  <meta http-equiv="Content-Security-Policy" content="${csp}">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>${WEBVIEW_TITLE}</title>
${codiconStyleUri ? `  <link rel="stylesheet" href="${codiconStyleUri}">\n` : ''}  <style>${WEBVIEW_DIAGRAM_BASE_CSS}</style>
</head>
<body>
  <div id="${WEBVIEW_APP_ROOT_ID}"></div>
  <script nonce="${nonce}" src="${wasmScriptUri}"></script>
  <script nonce="${nonce}" src="${diagramScriptUri}"></script>
</body>
</html>`;
}
