# 01: Esqueleto do componente `vscode-extension/webview/`

Status: pronto-para-agente
Onda: 1
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/diagrama-webview`, D1)

## Contexto
`customEditor.ts` (`getHtmlForWebview`, ~l.469-509) hoje carrega `dist/canvas-web.js` e chama `mountWorkbench`. O novo componente nasce em paralelo, atrás de uma constante interna de transição, até o ticket 12 cortar o antigo.

## Escopo
- `vscode-extension/webview/` com `main.ts` (`DiagramApp`), `tsconfig` próprio (DOM) e saída `dist/diagram.js` pelo `esbuild.js` da extensão.
- HTML novo com CSP por nonce, carregando só `dist/dbml-wasm.bundle.js`, `dist/diagram.js` e a fonte de codicons local.
- `DiagramApp` recebe `init` e renderiza o placeholder "Carregando…". A seleção do HTML novo ou antigo fica numa constante em `constants.ts`, sem setting público.
- Teste de guarda: falha se qualquer arquivo em `vscode-extension/` importar `packages/canvas-web` ou `canvas-web`.

## Aceite
- `npm run build` gera `dist/diagram.js`. Abrir um `.dbml` com a constante no modo novo mostra o webview novo sem erros de CSP no console.
- O teste de guarda passa e falha de propósito num import plantado em fixture.

## Verificação
```bash
cd vscode-extension && npm run build && npm test
```
