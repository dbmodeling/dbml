# Tarefas

Os tickets ficam em `openspec/changes/extensao-vscode-layout-nativo/issues/`. As ondas indicam dependência: tickets da mesma onda podem rodar em paralelo.

## 1. Fundação (onda 1)

- [x] 1.1 `01`: esqueleto do componente `vscode-extension/webview/` + build + CSP + guarda contra import do canvas-web
- [x] 1.2 `02`: `dbml-wasm` expõe métricas do cartão, `TABLE_COLORS` e rotas de arestas para o webview
- [x] 1.3 `03`: protocolo tipado `vscode-extension/shared/protocol.ts` (host ↔ diagrama)

## 2. Diagrama (onda 2)

- [x] 2.1 `04`: renderer SVG (grupos, cartões, enums, arestas), pan/zoom, ajustar, culling + benchmark 300 tabelas
- [x] 2.2 `05`: ponte de tema `--vscode-*`, fontes, codicons e alto contraste

## 3. Interação e UI nativa (onda 3)

- [x] 3.1 `06`: seleção, arrastar (sidecar), barra compacta e edições básicas por patch (nova tabela/enum, agrupar, excluir, auto-layout, foco)
- [x] 3.2 `07`: views Schema, Relationships e Files + welcome view + sincronia de seleção
- [x] 3.3 `08`: comandos, `editor/title`, keybindings com `when`, QuickPick "Ir para tabela"
- [x] 3.4 `09`: "Abrir DBML ao lado", `DiagnosticCollection` e itens da status bar

## 4. Edição completa e fluxos (onda 4)

- [x] 4.1 `10`: inspector fase 1 no webview (tabela, coluna, índice, enum, nota, cor, estado vazio)
- [x] 4.2 `11`: importar SQL, conectar ao banco (SecretStorage) e exportar (DBML, SQL, Mermaid, PNG/JPEG/SVG) por UI nativa

## 5. Corte e entrega (onda 5)

- [x] 5.1 `12`: remover o componente antigo (HTML com `mountWorkbench`, `dist/canvas-web.js`, `VsCodeTransport` na extensão e no canvas-web, tratadores órfãos, constante de transição), ajustar `sync-build.sh`, README/CHANGELOG, walkthrough, checklist de paridade e manual, proposta de ajuste do `CLAUDE.md` (ADR 0012). Verificar: `.vsix` sem `canvas-web.js` e testes do canvas-web inalterados

## 6. Fase 2 (onda 6)

- [x] 6.1 `13`: Properties como webview view na Secondary Sidebar e remoção do inspector embutido

## 7. Fechamento

- [x] 7.1 Code review acumulado (agente `revisor`) e `openspec validate extensao-vscode-layout-nativo --strict`
