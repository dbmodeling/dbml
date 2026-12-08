# Handoff: extensão VS Code com layout nativo

Checkpoint de 2026-12-07, 21:37. Branch `feat/vscode-native-layout`, HEAD `b3a2719`, sem push.

## Contexto em uma frase
A extensão VS Code ganha um componente de webview próprio, `vscode-extension/webview/`, com renderer SVG e UI nativa do VS Code: tree views, comandos, status bar, Problems e tema `--vscode-*`. Ela deixa de ser um clone do `canvas-web`, e só o núcleo `dbml-wasm` continua compartilhado (ADR `openspec/adr/0012-extensao-vscode-ui-nativa.md`). A CLI Web e o Desktop não mudam.

Fontes da verdade:
- `proposal.md`, `design.md` (D1–D9) e `specs/vscode/{diagrama-webview,workbench-nativo,protocolo-host}/spec.md`.
- `tasks.md` (ondas) e `issues/01..13`.
- Protótipo no Figma: https://www.figma.com/design/0ks9XSFkMuELkJDA13MYmj (página Screens).

## Estado dos tickets

| # | Ticket | Estado | Commit |
|---|---|---|---|
| 01 | Esqueleto do webview próprio + build + CSP + guarda anti-import do canvas-web | ✅ | `4e612c2` |
| 02 | `dbml-wasm`: `layout_metrics()`, `table_colors()`, `route_edges()` | ✅ | `f883af7` |
| 03 | Protocolo tipado (`shared/protocol.ts`) + `DiagramEditorStore` | ✅ | `bfb9b1a` |
| 04 | Renderer SVG, pan/zoom, ajustar, culling, benchmark 300 tabelas | ✅ | `75a0e05` |
| 05 | Ponte de tema `--dbm-*` ↔ `--vscode-*`, alto contraste, plumbing de codicons | ✅ | `bb38ced` |
| 06 | Seleção, arrastar, teclado, barra compacta, edições por patch | 🔄 em andamento (agente Sonnet em worktree) | — |
| 07 | Views Schema / Relationships / Files + sincronia de seleção | ✅ | `06bc049` |
| 08 | Comandos, `editor/title`, keybindings, QuickPick "Ir para tabela" | ⏳ depende de 06 | — |
| 09 | DBML ao lado, Problems, itens da status bar, zoom por QuickPick | ✅ | `4bc9083` |
| 10 | Inspector fase 1 dentro do webview | ⏳ depende de 06 | — |
| 11 | Importar SQL, conectar ao banco (SecretStorage), exportar | ✅ | `aef419b` |
| 12 | Remover o componente antigo (LEGACY, `canvas-web.js`, `VsCodeTransport`...) | ⏳ depende de 06, 08, 10, 11 | — |
| 13 | Properties na Secondary Sidebar (fase 2) | ⏳ depende de 10 e 12 | — |
| — | Code review acumulado (`revisor`) + `openspec validate --strict` | ⏳ no fim | — |

O ticket 06 foi disparado de `b3a2719`. Se a sessão caiu antes do merge, os worktrees ficam em `.claude/worktrees/agent-*`. Antes de redisparar, confira com `git worktree list` e veja se há commit neles com `git -C <worktree> log --oneline -2`.

Verificação no HEAD atual:
- `vscode-extension`: `tsc` limpo nos dois projetos, `npm run build` ok e `vitest` com 424/424.
- `cargo test -p dbml-wasm -p layout`: verde.

## O que falta, em ordem
1. **06:** quando terminar, fazer cherry-pick em `feat/vscode-native-layout`. Ele e o 11 (já mergeado) mexem em `webview/main.ts`, `webview/constants.ts`, `shared/protocol.ts` e `package.json`, então espere conflitos de união: mantenha os dois lados. Depois, rodar a verificação completa e remover os worktrees.
2. **Onda seguinte, em paralelo:** 08 (comandos e keybindings ligados ao registro de ações do 06, `webview/actions.ts`) e 10 (inspector fase 1).
3. **12:** remover o componente antigo. O ajuste da regra de sincronia no `CLAUDE.md` só entra com o OK do mantenedor.
4. **13:** Properties na Secondary Sidebar.
5. Code review acumulado (um agente `revisor`, Opus `medium`), aplicar as correções e rodar `openspec validate extensao-vscode-layout-nativo --strict`.
6. Teste manual no VS Code de verdade, nos 4 temas (claro, escuro e os dois de alto contraste). Confirmar a performance do SVG com 300 tabelas no paint real; se ficar ruim, usar o plano B (Canvas 2D, D3).

## Decisões tomadas durante a implementação
- **Discriminante das mensagens:** o webview manda `command` e o host manda `type`. A spec fala só em `type`, mas trocar quebraria o LEGACY. Reavaliar no ticket 12, quando o LEGACY sair.
- **Zoom:** `status.zoom` e `set_zoom.value` são fatores de escala, com 1 = 100% (documentado em `shared/protocol.ts`).
- **`reveal` de relação:** o nome vem como `ref.name` ou como o rótulo `orders.user_id → users.id`. O diagrama precisa aceitar os dois (ticket 06).
- **Edição externa:** existe a mensagem `externalChange` para quando o texto muda fora do diagrama. `update` continua sendo o resync completo.
- **`postToEditor`:** fica no provider (versão do ticket 09). O host fala com o webview de cada editor por `postToEditor(editorId, msg)`. A ativação usa `DbmlCustomEditorProvider.registerWithProvider()`.
- **Registro na ativação:** cada ticket registra o que é seu em uma função própria chamada a partir de `activation.ts`: `registerTreeViews`, `registerStatusAndDiagnostics` e, pelo 11, `registerNativeFlows`.
- **Comandos do 07:** `dbmodeling.newTable` e `dbmodeling.filterSchema` já existem. O ticket 08 deve reutilizá-los, não duplicar.
- **Tokens de cor:** o CSS do webview usa só os tokens `--dbm-*`, definidos em `webview/theme-tokens.ts`. Um teste (`src/webviewColors.test.ts`) barra cor literal em `webview/`, exceto na pasta `webview/test/`.
- **Mapeamento i18n:** há dois estilos de chave em `package.nls*.json`, `command.x.title` (07) e `dbmodeling.x.title` (09). Padronizar no review final.
- **Ticket 11:**
  - O host carrega o mesmo Wasm: o esbuild copia `dist/dbml_wasm_bg.wasm` e cria o alias `dbml-wasm-glue`.
  - O Mermaid vem do bloco extraído de `export_docs_markdown`, porque o Wasm não tem export Mermaid próprio.
  - A resposta de imagem do webview é `export_data`, porque `export_file` já existia com outro formato.
  - O dialeto é escolhido por QuickPick e a string de conexão é digitada com `password: true`. O ticket pedia campos em etapas.
  - Os blocos `commandPalette` duplicados do `package.json` foram unidos, e `openTextBeside` e `setZoom` ficaram ocultos fora do editor.
- **Interação de pan:** a roda do mouse faz pan; Ctrl/Meta + roda e a pinça fazem zoom no cursor. O botão primário só faz pan com a ferramenta Mão ou com espaço.
- **Benchmark com 300 tabelas** (wasm dev, DOM falso): abertura em ~400 ms (meta 2000) e passo de pan em ~0,02 ms (meta 16).

## Pendências de ambiente
- **`@vscode/codicons` não instalado:** um hook bloqueia `npm install` para agentes. O usuário precisa rodar `! cd vscode-extension && npm i -D -E @vscode/codicons`. Depois, virar `WEBVIEW_CODICONS_BUNDLED = true` em `vscode-extension/src/constants.ts`; o `esbuild.js` já copia o css e o ttf.
- **Worktrees dos agentes nascem em commit antigo:** todo prompt de agente começa com `git reset --hard feat/vscode-native-layout`, conferindo o HEAD esperado.
- **Sem `node_modules` nos worktrees:** os agentes fazem symlink do `node_modules` do checkout principal e copiam os artefatos ignorados (`packages/canvas-web/src/wasm/dbml_wasm_bg.wasm`, `packages/canvas-web/dist/index.js`).
- **Wasm desatualizado após mudança no núcleo:** se os testes Wasm do webview falharem com `layout_metrics is not a function`, rodar `./scripts/sync-build.sh`.
- **Saída do vitest:** o hook do RTK engole a saída. Use `rtk proxy npx vitest run`.
- **Arquivo fora dos commits:** o `sync-build` reescreve `crates/app/assets/sample.dbml.layout.json`, que fica fora dos commits de propósito.
- **`openspec/` no `.gitignore`:** use `git add -f` para versionar arquivos do change.

## Regras do projeto lembradas
- Tudo em pt-BR, com zero magic strings e zero magic numbers.
- Nunca commitar direto em `develop` ou `main`.
- Um code review só no fim, não por ticket.
- Testes em Windows e macOS são manuais, feitos pelo usuário depois.
- O usuário pediu Sonnet para implementar os tickets. Opus só em `medium`, e só para o review.
