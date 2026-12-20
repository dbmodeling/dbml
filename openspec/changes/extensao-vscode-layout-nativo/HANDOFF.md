# Handoff: extensão VS Code com layout nativo

Checkpoint de 2026-12-07, 21:50. Branch `feat/vscode-native-layout`, HEAD `8052d2b` + commit de docs, sem push.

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
| 06 | Seleção, arrastar, teclado, barra compacta, edições por patch | ✅ | `8052d2b` |
| 07 | Views Schema / Relationships / Files + sincronia de seleção | ✅ | `06bc049` |
| 08 | Comandos, `editor/title`, keybindings, QuickPick "Ir para tabela" | ✅ | `fa259d5` |
| 09 | DBML ao lado, Problems, itens da status bar, zoom por QuickPick | ✅ | `4bc9083` |
| 10 | Inspector fase 1 dentro do webview | ✅ | `767dc48` |
| 11 | Importar SQL, conectar ao banco (SecretStorage), exportar | ✅ | `aef419b` |
| 12 | Remover o componente antigo (LEGACY, `canvas-web.js`, `VsCodeTransport`...) | ✅ | `0b886de` |
| 13 | Properties na Secondary Sidebar (fase 2) | ✅ | `52fe49c` |
| — | Padronização i18n + `openspec validate --strict` | ✅ | HEAD |

Nenhum agente está rodando. Não há worktrees de agente pendentes; confira com `git worktree list`.

Verificação no HEAD atual:
- `vscode-extension`: `tsc` limpo nos dois projetos, `npm run build` ok e `vitest` com 506/506 (46 arquivos, incluindo os testes com o Wasm real).
- `packages/canvas-web`: `vitest` com 233/233 (34 arquivos) após remoção do `VsCodeTransport`.
- `cargo test -p dbml-wasm -p layout`: verde (67/67).
- `./scripts/check-web-assets.sh`: verde.
- `openspec validate extensao-vscode-layout-nativo --strict`: válido.

## O que falta (manual / mantenedor)
1. Instalar `@vscode/codicons` (`cd vscode-extension && npm i -D -E @vscode/codicons`) e virar `WEBVIEW_CODICONS_BUNDLED = true` em `vscode-extension/shared/protocol.ts`.
2. Teste manual no VS Code real seguindo `issues/checklist-manual.md` (4 temas, teclado, 300 tabelas no paint real do SVG, Windows/macOS).
3. Aprovar o ajuste da regra de sincronia no `CLAUDE.md` / `AGENTS.md` (ADR 0012).
4. **Decisão do ticket 13 superada (2026-12-08, ticket A de `.scratch/vscode-figma-gaps/`):** a view `dbmodeling.propertiesView` agora fica em `viewsContainers.secondarySidebar` e `engines.vscode` subiu para `^1.106.0`. Ver a seção "Properties funcional e na Secondary Sidebar".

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
- **Ticket 06:**
  - **Ids de ação** (em `shared/protocol.ts`, re-exportados por `src/constants.ts`): `SelectTool`, `HandTool`, `NewTable`, `NewEnum`, `GroupSelection`, `DeleteSelection`, `Relayout`, `FocusMode`, `ZoomOut`, `ZoomIn`, `ZoomFit`, `ZoomToSelection`. O ticket 08 liga comandos e keybindings a eles.
  - **Registro único:** `ActionRegistry.run(id)` em `webview/actions.ts`; `DiagramApp.runAction(id)` atende a barra, os atalhos e o `run_action`.
  - **Atalhos de canvas:** V, H, T, E, F, Ctrl+L, Delete/Backspace, setas, Esc e Shift+1. Os outros Ctrl passam para o VS Code. Agrupar e Modo foco não têm atalho.
  - **Edição:** `apply_command` do `dbml-wasm` e `apply_patch`, numa fila de um patch por vez (`webview/patch-queue.ts`). Seleção mista gera um patch por tipo, então o undo é por tipo.
  - **Arrastar e auto-layout:** gravam só o sidecar (`save_layout` com debounce).
  - **Mensagens ao host:** o webview envia `outline`, `diagnostics`, `status` (só quando muda) e `selection_changed`. O `reveal` vindo do host não volta como eco.
  - **Grupo:** a seleção é só visual; o host recebe `null`, porque `ElementKind` não tem grupo.
  - **Refs:** uma ref sem nome é publicada pelo rótulo `a.id → b.id`. `refLabel` e `refElementName` estão em `shared/outline.ts`.
  - **Barra:** fica no canto superior esquerdo e mostra texto curto enquanto `WEBVIEW_CODICONS_BUNDLED` for false (constante agora em `shared/protocol.ts`).
  - **Não feito:** seleção por retângulo.
  - **Testes de export do 11:** agora filtram só as respostas `export_data`, porque o diagrama também posta `outline` e `status`.
- **Interação de pan:** a roda do mouse faz pan; Ctrl/Meta + roda e a pinça fazem zoom no cursor. O botão primário só faz pan com a ferramenta Mão ou com espaço.
- **Benchmark com 300 tabelas** (wasm dev, DOM falso): abertura em ~400 ms (meta 2000) e passo de pan em ~0,02 ms (meta 16).

## Ticket C: sidebar, menus e abas (`.scratch/vscode-figma-gaps/tickets.md`)
- **Container DB MODELING:** views na ordem Schema, Relationships, Problems (`dbmodeling.problemsView`) e Connections (`dbmodeling.connectionsView`). Schema mostra grupos com "N tabelas" e tabelas com "N colunas" (textos em pt-BR em `TREE_TEXT`); título com `+`, filtro e o recolher tudo nativo (`showCollapseAll`).
- **Problems:** lê `provider.diagnostics` do documento do editor ativo e atualiza com `onDidChangeDiagnostics` e a troca do editor ativo. Clicar executa `vscode.openWith` com o editor `default` e a seleção da linha, então abre no texto, nunca no diagrama.
- **Connections:** o `SecretStorage` não lista chaves, então a view consulta `dbmodeling.connection.<banco>` dos bancos de `SAVEABLE_DIALECTS` (Postgres, MySQL, SQL Server; SQLite é só arquivo). A descrição mostra `usuario@host:porta/banco`, nunca a senha. Ações: `+` no título (conectar), "plug" e "lixeira" inline por conexão. `dbmodeling.connectDatabase` aceita o banco (string ou nó da árvore) e então pula o QuickPick de banco e usa a conexão guardada sem perguntar. "Esquecer" (`dbmodeling.forgetConnection`, oculto da palette) pede confirmação em aviso sem modal.
- **Decisão: a view Files saiu do container.** Removidos a view `dbmodeling.workspaceView`, o provider, o watcher e o comando `dbmodeling.refresh`. O conteúdo virou ação: "Abrir DB Modeling" (`openWorkbench`) abre o `.dbml` ativo; senão, se o workspace tem vários, abre um QuickPick ordenado por caminho (`pickDbmlFile`); se não tem nenhum, oferece criar ou abrir o exemplo. "Novo esquema" e "Abrir um .dbml" continuam nos welcomes do Schema e do Problems. Não ficou view recolhida porque a lista só duplicava o Explorer.
- **editor/title:** a ordem visível já estava certa (abrir DBML ao lado, ajustar, exportar imagem, Properties); o `…` guarda o resto. Mudanças: ícone de "Abrir DBML ao lado" virou `$(json)` (`{}`); não existe alternar grade no webview, então o `#` é o "Ajustar à tela" (`$(screen-full)`); "Abrir no canvas" não aparece mais no próprio diagrama (`activeCustomEditorId != dbmodeling.editor`).
- **Decisão: duas abas (texto + diagrama).** O `priority` do custom editor continua `option` e `openCanvas` não mudou. Subir para `default` faria todo `.dbml` abrir no diagrama, inclusive diffs do Source Control e conflitos de merge, e quebraria o padrão `text` do `dbmodeling.defaultEditor`. Em vez disso, a configuração ganhou o valor `both`: `registerOpenTextAndDiagram` (`src/openTextAndDiagram.ts`) abre o diagrama como aba ao lado do texto, no mesmo grupo, com `preserveFocus`, e devolve o foco ao texto. Regras: uma vez por documento (fechar a aba do diagrama não a reabre até o documento fechar), só esquemas `file`/`untitled`/`vscode-vfs`, nunca em diff (a aba ativa precisa ser `TabInputText`), e não abre se já existe um diagrama daquele documento. O padrão continua `text`, então nada muda para quem não ativar. **Pendência de decisão do mantenedor:** se quiser que o comportamento do Figma seja o padrão, trocar `default` de `dbmodeling.defaultEditor` para `both` no `package.json` (e o teste do manifesto).
- **Teste manual pendente:** o comportamento de abas (foco, ordem das abas, preview) só se confirma no VS Code real; os testes usam um mock de `tabGroups`.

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

## Properties funcional e na Secondary Sidebar (ticket A, 2026-12-08)

### Causa raiz do "clicar na tabela não mostra propriedades"
`WebviewPanel.active` não significa "é o editor ativo", significa "tem o foco". No código do VS Code, `updateWebviewViewStates` calcula `active` a partir da *webview ativa* (a que tem o foco); ao focar a view Properties (outra webview) ou qualquer árvore, o diagrama recebe `active: false`. O `customEditor.ts` tratava isso com `store.setActive(undefined)`, então o Properties perdia o documento e voltava ao "Selecione uma tabela...". O mesmo erro fazia o Schema/Relationships voltarem ao estado "nenhum diagrama aberto" ao clicar neles.

Correção:
- `customEditor.ts` só marca o diagrama como ativo (`active === true`); não limpa mais ao perder o foco.
- Novo `src/activeDiagram.ts` (`registerActiveDiagramTracking`, chamado em `activation.ts`): limpa o ativo só quando a aba ativa do grupo ativo (`window.tabGroups`) passa a ser outra coisa que não o `dbmodeling.editor`. Sem aba ativa, não limpa. O fechamento do diagrama continua limpando em `DiagramEditorStore.unregister`.
- Efeito colateral aceito: com o foco fora do diagrama, a status bar continua mostrando as contagens do último diagrama ativo (é o comportamento normal de uma status bar de editor).

### Revelar a view ao selecionar
`PropertiesViewProvider` assina o store no construtor (não no `resolveWebviewView`, porque com o container fechado a view nem existe). Seleção não vazia do editor ativo:
- view já criada: `view.show(true)` (`preserveFocus`);
- view não criada: o único jeito de abri-la é o comando `dbmodeling.propertiesView.focus`, que rouba o foco, então logo depois roda `workbench.action.focusActiveEditorGroup` para devolvê-lo ao diagrama.
Limitação: se o usuário fechar a Secondary Sidebar, a próxima seleção a reabre. É o que o ticket pede ("revelar se estiver oculta").

### Secondary Sidebar
- O contribution point `viewsContainers.secondarySidebar` entrou no **VS Code 1.106** (release notes de outubro de 2025, seção "View containers in Secondary Side Bar"). Confirmado também no schema do VS Code 1.149 instalado (`activitybar`, `panel`, `secondarySidebar`).
- `engines.vscode` foi de `^1.85.0` para `^1.106.0`. Não há fallback: o container `panel` saiu do manifesto. Quem estiver em VS Code < 1.106 não consegue instalar a extensão (o Marketplace filtra por `engines`); a alternativa seria manter o `panel` e deixar o usuário arrastar a view, o que a spec rejeitou.
- `@types/vscode` ficou em `1.85.0`: `npm install` é bloqueado por hook para agentes e o pacote 1.106+ não está em `node_modules`. Nada do que a extensão usa exige tipos mais novos (`tabGroups` existe desde 1.67). O `vsce package` só exige `@types/vscode <= engines`, que continua valendo. O tarball `@types/vscode-1.145.0.tgz` já está no cache do npm do mantenedor: `cd vscode-extension && npm i -D -E @types/vscode@1.106.0` e depois alinhar o pin.
- Teste de manifesto novo: a view fica num container `secondarySidebar`, o `panel` não existe e `engines >= 1.106`.

### Conteúdo do formulário (tela 1 e 3 do Figma)
- `webview/inspector.ts`: cabeçalho da tabela (ícone `codicon-table`, nome editável e o tipo "table"), campo Group com a descrição "TableGroup this table belongs to.", Header color com uma amostra por cor de `TABLE_COLORS` (`table_colors()` do Wasm), Note, lista COLUMNS com contagem, ícone de chave só nas PK, linha inteira selecionável (botão, com `aria-pressed`) e botão primário "Add column". O campo "Nome" separado virou o nome do cabeçalho (mesmo `data-field="table-name"`). Seção de índices, "Nova relação (FK)" e excluir tabela ficam como estavam.
- Estado vazio (tela 3): texto, botão primário "New table" e link "Import SQL DDL" (já existia; só mudou o texto por idioma).
- **i18n do webview:** `webview/inspector-i18n.ts` tem `INSPECTOR_TEXT_EN`; `INSPECTOR_TEXT` (pt-BR) continua sendo a referência das chaves (tipo `InspectorText`). O host passa `vscode.env.language` em `<html lang>` (`buildDiagramHtml({ lang })`, saneado) e `properties.ts` escolhe com `inspectorTextFor(document.documentElement.lang)`: `pt*` usa pt-BR, o resto inglês. O manifesto continua em `package.nls*.json` (o nome da view já estava lá).
- Pendente de i18n: rótulos de `REF_KINDS`, `REF_ACTIONS`, `INDEX_TYPES` (`(Padrão)`) e `COLUMN_FLAGS` (aria-labels) ainda são pt-BR fixos; são opções de selects e cabem num próximo passo.
- Enum e Ref ainda usam o cabeçalho antigo (seção com título); só a tabela ganhou o cabeçalho do Figma.


## Revisão 7.1 (2026-12-19)

Code review acumulado do PR #181 (`25dc4d3...1e3ccd7`). Regra aplicada: funcionalidade já entregue não é removida; onde código e spec divergiam, a spec passou a registrar a decisão tomada. A tarefa 7.1 está `[x]` em `tasks.md`.

### Specs e artefatos atualizados
- **View Files removida** (`specs/vscode/workbench-nativo`, `issues/07-*`): o requirement das views passa a listar Schema e Relationships (Problems e Connections como escopo aceito) e ganhou cenários "View Files removida" e "Abrir DB Modeling sem a view Files". Motivo: a lista de `.dbml` duplicava o Explorer (seção "Ticket C" acima).
- **Properties só na Secondary Sidebar, sem fallback no painel, `engines.vscode ^1.106.0`** (requirement "Properties na Secondary Sidebar", D7 e o risco correspondente em `design.md`, `issues/13-*`).
- **Conectar ao banco com uma string de conexão única** (cenário em `workbench-nativo` e `issues/11-*`), no lugar dos campos em etapas do rascunho.
- **Protocolo:** novo requirement "Discriminante por direção" em `protocolo-host`: o webview manda `command` e o host manda `type`. O código não mudou. O cenário "Tipo desconhecido" passou a falar em `command`.
- **Ticket 12 e `diagrama-webview`:** o aceite "`rg VsCodeTransport` não acha nada" exclui os testes de guarda (`diagramHtml.test.ts`, `legacyRemoval.test.ts`), que citam o nome de propósito.
- **Escopo aceito** (nova seção em `design.md`): view Problems, view Connections, `defaultEditor` padrão `both`, publicação (`.vsix` na Release, Open VSX e Marketplace com `VSCE_PAT`), criar relação arrastando da coluna, renomear no cartão e paridade do Properties com o Desktop. Isso também resolve a "pendência de decisão do mantenedor" sobre o padrão `both` na seção "Ticket C".
- **`tasks.md`:** 1.3 aponta para `shared/protocol.ts`; 3.3, 4.1, 5.1 e 6.1 marcadas `[x]` (commits `fa259d5`, `767dc48`, `0b886de`, `52fe49c`, já na branch).

### Código corrigido
- **`vscode-extension/webview/`:** `inspector.ts` deixou de usar IDs literais de `data-action`/`data-field`/`fieldKey`. Eles vivem em `INSPECTOR_ACTION`, `INSPECTOR_FIELD` e `INSPECTOR_KEY_OF` (chaves com sufixo) em `inspector-constants.ts`, e os testes do webview usam as mesmas constantes. `main.ts` deriva o tipo `Channel` de `DIAGRAM_COMMAND` (o canal de deduplicação passa a ser o próprio `command`). A fórmula da âncora da coluna virou `columnAnchorY(metrics, index)` em `scene-model.ts`, com teste.
- **`crates/dbml-wasm`:** o fallback de posições faltantes vive em `scene::positions_with_fallback`, usado por `route_edges_for_source` e por `AnalyzedDocument`. Efeito: a rota solta passa a seguir o mesmo caminho da cena (`resolve_table_positions`), como o doc comment já prometia. `compute_scene` e `route_edges` reaproveitam o leitor de posições de `session.rs` (`positions_from_js` e `try_positions_from_js`, esta mantém o erro de formato inválido de `route_edges`); as duas funções passaram a receber `&JsValue` (a API JS não muda). Doc comments novos do PR (`LayoutMetrics`, `# Errors`) traduzidos para pt-BR.
- **`CLAUDE.md`:** a regra "Zero magic strings" lista também `vscode-extension/webview/constants.ts` e `vscode-extension/webview/inspector-constants.ts` (bundle separado do webview).

### Parte 2 (host da extensão, atalhos, docs e testes)
- **`src/hostCommands.ts` (novo):** `applyDiagramPatch` com o comportamento completo (versão ou texto velho rejeitados com reenvio do estado atual; edição recusada avisa o usuário) e `runSharedCommand` com um mapa de handlers para os comandos que o diagrama (`customEditor.ts`) e a view Properties (`propertiesView.ts`) tratam igual (`apply_patch`, `import_sql`). `ackFor` monta o `result` (com `version` no `apply_patch`). Comando novo igual nos dois entra no mapa; `ready`, `new_table` e o resto continuam nos `switch` de cada roteador. Efeito para o Properties: passa a reenviar o estado e a avisar uma vez (`warnOnce`) quando o VS Code recusa a edição. Textos em `PATCH_TEXT` (`constants.ts`). Testes: `hostCommands.test.ts` e o bloco "apply_patch compartilhado" em `propertiesView.test.ts`.
- **Atalho de "Ir para tabela…":** `Ctrl+Alt+G` / `Cmd+Alt+G` (era `Ctrl+Shift+O`, "Go to Symbol in Editor"). Segue o padrão `Ctrl+Alt+letra` dos outros atalhos da extensão e não existe nos atalhos padrão do VS Code; o único `Ctrl+Alt+G` do código do VS Code (`terminal.sendSequence.contribution.ts`) vale só com o terminal focado, e o `when` do diagrama não vale lá. `commands.test.ts` agora tem uma lista de atalhos padrão proibidos bem maior (inclui `ctrl+shift+o`, `ctrl+g`, `ctrl+shift+g`, `ctrl+p`...). README, `CHANGELOG.md` (raiz e extensão), ticket 08 e o checklist manual atualizados. O `Ctrl+Shift+O` do Connections no canvas-web (Web/CLI) é outro caso, fora da extensão, e não mudou.
- **README:** a seção Settings já dizia `default both` (igual ao manifesto); nada a corrigir. Capturas de tela novas ficam manuais.
- **`legacyRemoval.test.ts`:** falha explícita (com a dica de rodar `npm run build`) quando `dist/` não tem os bundles, em vez de passar sem verificar. Novo teste lê o `.vsix` de `target/vsix/` (diretório central do zip, sem dependência nova; `it.skipIf` quando não há `.vsix`) e exige: sem `canvas-web.js`, sem `.ts`, com `bin/<alvo>/dbml[.exe]` e `dist/diagram.js`.

### O que fica manual
- Capturas de tela novas do README/Marketplace.
- `issues/checklist-manual.md` inteiro (inclui o atalho novo em VS Code real, em Windows, Linux e macOS).
- Codicons: conferir no VS Code real que os ícones do `webview` (inspector, toolbar) aparecem com `WEBVIEW_CODICONS_BUNDLED`.
- `@types/vscode` ainda em `1.85.0` (ver "Secondary Sidebar").
