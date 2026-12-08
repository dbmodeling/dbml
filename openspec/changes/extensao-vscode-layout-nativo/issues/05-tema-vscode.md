# 05: Ponte de tema `--vscode-*`, fontes e codicons

Status: pronto-para-agente
Onda: 2 (depende de 01)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/diagrama-webview`, D4)

## Escopo
- `webview/theme-tokens.ts`: mapa papel visual → variável `--vscode-*` (tabela no `design.md`, D4) aplicado como CSS custom properties no root do webview. Nenhuma cor literal fora de `TABLE_COLORS` e do `headercolor` do DBML.
- Fontes: `--vscode-font-family`/`--vscode-font-size` na UI e `--vscode-editor-font-family` em colunas e tipos.
- `@vscode/codicons` empacotado localmente (CSP `font-src` com `webview.cspSource`).
- Alto contraste: `contrastBorder`/`contrastActiveBorder`. `MutationObserver` na classe do `<body>` só para o que CSS não resolve.

## Aceite
- Teste: nenhum `#rrggbb` literal em `webview/**/*.ts|css` fora do módulo de paleta.
- Manual: Dark Modern, Light Modern, High Contrast e High Contrast Light trocam ao vivo sem recarregar.

## Verificação
```bash
cd vscode-extension && npm test
```
