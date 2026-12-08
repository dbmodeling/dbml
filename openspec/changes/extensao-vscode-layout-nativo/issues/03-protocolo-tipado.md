# 03: Protocolo tipado host ↔ diagrama

Status: pronto-para-agente
Onda: 1
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/protocolo-host`)

## Contexto
Os tipos atuais estão espalhados entre `packages/canvas-web/src/constants.ts` (l.106-139) e `vscode-extension/src/constants.ts` (l.31-43). O host trata os comandos em `customEditor.ts` (~l.255-420), com fila serializada para `apply_patch`/`save_*`.

## Escopo
- `vscode-extension/shared/protocol.ts`: união discriminada `HostToDiagram` (`init`, `update`, `externalChange`, `run_action`, `reveal`, `set_zoom`, resultados de export/introspecção) e `DiagramToHost` (`ready`, `apply_patch`, `save_layout`, `diagnostics`, `outline`, `selection_changed`, `status`, `export_file`). Importado pelo host e pelo webview.
- Adaptar o handler do host para o novo protocolo, mantendo a fila serializada. Mensagens desconhecidas são ignoradas e logadas no canal de saída.
- Nenhuma string de tipo fora de `protocol.ts`.

## Aceite
- Testes Vitest do host: `outline` atualiza o estado do editor ativo, patches em sequência rápida são aplicados em ordem, e um tipo desconhecido é ignorado sem exceção.

## Verificação
```bash
cd vscode-extension && npm test
```
