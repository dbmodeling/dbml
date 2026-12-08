# ADR 0012: Extensão VS Code com UI própria e nativa

**Status:** proposta (2026-12-07)
**Change:** `openspec/changes/extensao-vscode-layout-nativo/`

## Contexto
A regra de sincronia do `CLAUDE.md` exige que mudanças de UX valham nas 3 modalidades (Desktop, CLI Web e VS Code). A extensão cumpria isso embutindo o workbench do `packages/canvas-web`. Dentro do VS Code, o resultado duplica a UI nativa e ignora o tema do usuário.

## Decisão
- A extensão VS Code tem um **componente de webview próprio** (`vscode-extension/webview/`) que desenha só o diagrama, com tema `--vscode-*`. O resto da interface usa a API nativa: views em árvore, menus, editor de texto, Problems e status bar.
- A extensão **não importa** `packages/canvas-web`. O único código compartilhado é o núcleo via `dbml-wasm`: parse, layout e patches.
- **Desktop e CLI Web** continuam iguais entre si. A regra de sincronia vale entre eles, e para a extensão vale só no **núcleo** (semântica DBML, patches, sidecar) e nos **comandos semânticos**, não no layout.

## Consequências
- Uma ação semântica nova (ex.: "criar índice") precisa ser exposta também na extensão, mas com a UI nativa dela.
- O `canvas-web` fica livre para evoluir junto com o Desktop sem quebrar a extensão.
- Existem dois renderers de diagrama (canvas-web e webview da extensão). As métricas do cartão e a paleta vêm de constantes do núcleo (`layout`: `CARD_W`, `HEADER_H`, `ROW_H`, `TABLE_COLORS`), expostas pelo `dbml-wasm`.
