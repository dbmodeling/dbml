# 04: Renderer SVG, pan/zoom e culling

Status: pronto-para-agente
Onda: 2 (depende de 01 e 02)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/diagrama-webview`, D3)
Agente: `implementador` escalado para Opus `medium` (canvas).

## Escopo
- `SceneRenderer`: grupos (fundo tingido a 7% e borda tracejada com a cor do grupo), cartões de tabela (faixa de cor, nome, contagem, linhas com ícone PK/FK, nome e tipo), enums e arestas (rotas do `dbml-wasm`). Posições vêm do sidecar, com fallback para `compute_diagram_positions`.
- `Viewport`: pan (arrastar com a Mão/espaço, roda), zoom no cursor, "ajustar à tela" ao abrir sem viewport salvo. Viewport salvo no sidecar como hoje.
- Culling: cartões e arestas fora da vista com `display:none`. Benchmark de 300 tabelas em teste (tempo de render inicial e de um passo de pan).
- Acessibilidade: cada cartão é focável, com `role` e `aria-label` ("Tabela users, 4 colunas").

## Aceite
- O diagrama de `crates/app/assets/sample.dbml` renderiza igual ao protótipo (Figma, tela 1) em estrutura.
- O benchmark de 300 tabelas fica abaixo da meta registrada no teste. Se não ficar, registrar e abrir decisão sobre o plano B (Canvas 2D).

## Verificação
```bash
cd vscode-extension && npm test
```
