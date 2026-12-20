# 13: Properties na Secondary Sidebar (fase 2)

Status: pronto-para-agente
Onda: 6 (depende de 12)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (specs `vscode/workbench-nativo` e `vscode/protocolo-host`, D7)

## Escopo
- `PropertiesViewProvider` (`WebviewViewProvider`) contribuído para a Secondary Sidebar. **Decisão final:** só Secondary Sidebar, sem fallback no painel; `engines.vscode` subiu para `^1.106.0` (primeira versão com `viewsContainers.secondarySidebar`). Ver D7 no `design.md`.
- Reaproveitar o código do inspector do ticket 10 como entrada própria (`dist/properties.js`). A seleção chega pelo host (`selection_changed` → view), e as edições voltam como `apply_patch` do documento ativo. A view nunca fala direto com o diagrama.
- Remover o painel embutido do webview do diagrama.
- Estado vazio igual ao da tela 3 do protótipo.

## Aceite
- Testes: seleção no diagrama atualiza a view e uma edição na view gera `apply_patch` no documento ativo. Com dois diagramas abertos, a view segue o ativo.

## Verificação
```bash
cd vscode-extension && npm test
```
