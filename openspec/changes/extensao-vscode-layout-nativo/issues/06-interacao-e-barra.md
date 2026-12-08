# 06: Seleção, arrastar, barra compacta e edições básicas

Status: pronto-para-agente
Onda: 3 (depende de 03, 04 e 05)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/diagrama-webview`, D6, D8)
Agente: `implementador` escalado para Opus `medium` (canvas + `dbml-edit`).

## Escopo
- `SelectionController`: clique, Shift+clique, retângulo, Esc. Emite `selection_changed`.
- Arrastar cartões grava posições via `save_layout` (sidecar), sem patch no DBML.
- `Toolbar` horizontal no topo central: Selecionar, Mão | Nova tabela, Novo enum, Agrupar | Auto-layout, Modo foco | Zoom −, %, Zoom +, Ajustar. Tooltips com atalho e `aria-label`.
- Ações por `ActionId`, num registro único do webview usado pela barra, pelos atalhos e por `run_action`: nova tabela, novo enum, agrupar seleção, excluir, auto-layout, modo foco (1/2 hops). As edições viram patches do `dbml-wasm` via `apply_patch`.
- Atalhos do canvas valem só com foco no diagrama. Ctrl+K, B, E, T e N não são capturados.

## Aceite
- Testes do webview: cada `ActionId` gera o patch/mensagem esperado, a barra e `run_action` executam o mesmo caminho, e o arrastar emite só `save_layout`.
- Manual: Ctrl+Z na aba do diagrama desfaz "nova tabela".

## Verificação
```bash
cd vscode-extension && npm test
```
