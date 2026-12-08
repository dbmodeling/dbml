import { describe, expect, it } from 'vitest';
import { WEBVIEW_HTML_MODE, ACTIVE_WEBVIEW_HTML_MODE } from './constants.js';
import { buildDiagramHtml } from './diagramHtml.js';
import { DbmlCustomEditorProvider } from './customEditor.js';
import { openEditor, WEBVIEW_CSP_SOURCE } from './test/harness.js';
import { resetMock } from './test/vscode-mock.js';

const input = {
  nonce: 'abc123',
  cspSource: 'vscode-webview://x',
  wasmScriptUri: 'vscode-webview://x/dist/dbml-wasm.bundle.js',
  diagramScriptUri: 'vscode-webview://x/dist/diagram.js',
};

describe('buildDiagramHtml', () => {
  const html = buildDiagramHtml(input);

  it('carrega só o bundle wasm e o diagram.js, ambos com nonce', () => {
    const scripts = [...html.matchAll(/<script\b[^>]*>/g)].map((m) => m[0]);
    expect(scripts).toEqual([
      `<script nonce="abc123" src="${input.wasmScriptUri}">`,
      `<script nonce="abc123" src="${input.diagramScriptUri}">`,
    ]);
  });

  it('não referencia o workbench do canvas-web', () => {
    expect(html).not.toMatch(/canvas-web|mountWorkbench|DbModelingCanvasLib|VsCodeTransport/);
  });

  it('CSP: nonce nos scripts, sem unsafe-inline em script, fonte local via cspSource', () => {
    const csp = /Content-Security-Policy" content="([^"]+)"/.exec(html)?.[1] ?? '';
    expect(csp).toContain("default-src 'none'");
    expect(csp).toContain("script-src 'nonce-abc123' 'wasm-unsafe-eval'");
    expect(csp).not.toMatch(/script-src[^;]*unsafe-inline/);
    expect(csp).toContain(`font-src ${input.cspSource}`);
    expect(csp).toContain(`style-src ${input.cspSource}`);
  });

  it('sem codiconStyleUri não referencia CSS de codicons', () => {
    expect(html).not.toContain('<link');
  });

  it('com codiconStyleUri carrega o CSS local dos codicons antes do estilo base', () => {
    const withCodicons = buildDiagramHtml({ ...input, codiconStyleUri: 'vscode-webview://x/dist/codicon.css' });
    expect(withCodicons).toContain('<link rel="stylesheet" href="vscode-webview://x/dist/codicon.css">');
    expect(withCodicons.indexOf('<link')).toBeLessThan(withCodicons.indexOf('<style>'));
  });

  it('expõe o elemento raiz do app', () => {
    expect(html).toContain('<div id="app"></div>');
  });
});

describe('seleção do HTML do webview', () => {
  it('por padrão a extensão publicada continua no workbench antigo', async () => {
    expect(ACTIVE_WEBVIEW_HTML_MODE).toBe(WEBVIEW_HTML_MODE.LEGACY);
    resetMock();
    const h = await openEditor(DbmlCustomEditorProvider);
    expect(h.html()).toContain('mountWorkbench');
    expect(h.html()).toContain('canvas-web.js');
  });

  it('o modo novo usa diagram.js e a cspSource do webview', async () => {
    resetMock();
    const h = await openEditor(DbmlCustomEditorProvider, { htmlMode: WEBVIEW_HTML_MODE.NATIVE });
    expect(h.html()).toContain('diagram.js');
    expect(h.html()).not.toMatch(/canvas-web|mountWorkbench/);
    expect(h.html()).toContain(`font-src ${WEBVIEW_CSP_SOURCE}`);
  });
});
