# Design

## Contexto

- **Como a extensão monta a UI hoje:**
  - `vscode-extension/src/customEditor.ts` (provider `dbmodeling.editor`, `CustomTextEditor`) gera o HTML do webview com CSP por nonce (`getHtmlForWebview`, ~l.469-509). Esse HTML carrega `dist/dbml-wasm.bundle.js` e `dist/canvas-web.js`, uma cópia de `packages/canvas-web/dist/index.js` feita por `esbuild.js`.
  - O HTML chama `DbModelingCanvasLib.mountWorkbench(root, new VsCodeTransport(), window.DbModelingParser)`.
- **Protocolo atual:**
  - O host trata, em `customEditor.ts` (~l.255-420), os comandos `apply_patch`, `save_document`, `save_layout`, `export_file`, `open_file`, `new_file`, `diagnostics`, `ready`, `introspect`, `test_connection`, `check_cli`, `git_base`, `acp_command`, `save_session` e `save_guide_state`. `apply_patch` e `save_*` passam por uma fila serializada.
  - O host envia `init`, `update`, `delta`, `result`, `externalChange`, `diagnostics`, `test_connection_result` e `introspect_result`. As constantes ficam em `packages/canvas-web/src/constants.ts` (l.106-139) e `vscode-extension/src/constants.ts` (l.31-43).
- **O que já existe de nativo:** view `dbmodeling.workspaceView` ("Esquemas DBML", lista de `.dbml`, `activation.ts`), comandos `openWorkbench`, `newFile`, `refresh` e `openCanvas`, e o item de status "$(database) DB Modeling".
- **Testes:** Vitest em `vscode-extension` (`src/**/*.test.ts`, mock `src/test/vscode-mock.ts`) e em `packages/canvas-web/test/`.
- **Protótipo:** Figma, página Screens, telas 1 (diagrama com seleção), 2 (aba de texto) e 3 (sem seleção). Os tokens estão na coleção `VS Code · Dark Modern`.

## Objetivos / Não objetivos

**Objetivos:**
- A extensão deve parecer parte do VS Code: tema, fontes, ícones e lugares nativos para cada função.
- Um componente de webview pequeno, que só desenha e edita o diagrama, sem depender do `canvas-web`.
- Paridade semântica com as ações essenciais (ver matriz abaixo).

**Não objetivos:**
- Mudar o `canvas-web`, a CLI Web ou o Desktop.
- Agente ACP e diff com git na extensão (change futura).

## Decisões

### D1. Componente novo em `vscode-extension/webview/`
- **Estrutura:** TypeScript empacotado pelo `esbuild.js` da extensão em `dist/diagram.js`. Classes pequenas: `DiagramApp` (estado + mensagens), `SceneRenderer` (SVG), `Viewport` (pan/zoom), `SelectionController`, `Toolbar`, `Inspector` e `ThemeBridge`.
- **Sem framework.** O DOM é mínimo, como hoje no canvas-web, sem React/Lit.
- **Alternativa descartada:** um "modo host" opt-in dentro do `canvas-web`. Ela foi rejeitada pelo mantenedor, porque acopla a extensão ao workbench web e mantém o código morto de titlebar, rail e status.

### D2. Só o núcleo é compartilhado
- O webview usa o `dbml-wasm`, que já é empacotado, para tudo: parse, diagnostics, posições (`compute_diagram_positions`), roteamento de arestas e patches de edição (`dbml-edit`).
- As métricas (`CARD_W`, `HEADER_H`, `ROW_H`, `GROUP_PAD`) e a paleta `TABLE_COLORS` passam a ser **exportadas pelo `dbml-wasm`** se ainda não forem. Assim nenhuma constante fica duplicada no TS da extensão.
- Nenhum `import` de `packages/canvas-web`. Um teste de build falha se aparecer um.

### D3. Renderização em SVG
- **Por que SVG:** herda as `--vscode-*` por CSS sem repintar, tem foco e ARIA por elemento (acessibilidade), dá export SVG/PNG direto e é nítido em qualquer zoom.
- **Desempenho:** culling por viewport (cartões fora da vista viram `display:none`) e `transform` no grupo raiz para pan/zoom. A meta é 300 tabelas com pan a 60 fps.
- **Alternativa:** Canvas 2D, como o canvas-web. É mais rápido em esquemas enormes, mas não segue o tema por CSS e tem acessibilidade pobre. Fica como plano B se a meta falhar.

### D4. Tema só por `--vscode-*`
- Um mapa centralizado (`webview/theme-tokens.ts`) liga cada papel visual a uma variável do VS Code:
  - Fundo do canvas: `editor-background`.
  - Cartão: `editorWidget-background` e `widget-border`.
  - Texto: `foreground` e `descriptionForeground`.
  - Seleção e foco: `focusBorder` e `list-activeSelectionBackground`.
  - Arestas: `editorLineNumber-foreground`.
  - Grade: `editorIndentGuide-background`.
  - Erro: `errorForeground`.
- Em alto contraste, usa `contrastBorder` e `contrastActiveBorder`.
- A classe do `<body>` (`vscode-light`, `vscode-dark`, `vscode-high-contrast`, `vscode-high-contrast-light`) é observada por `MutationObserver`, mas a maior parte do tema é CSS puro e não precisa de JS.
- Só as faixas de cabeçalho usam `TABLE_COLORS` ou o `headercolor` do DBML.
- **Fontes:** `--vscode-font-family` / `--vscode-font-size` na UI e `--vscode-editor-font-family` para nomes de colunas e tipos.
- **Ícones:** `@vscode/codicons` empacotado como fonte local, respeitando a CSP.

### D5. Funções fora do diagrama vão para a UI nativa
| Hoje no workbench | Na extensão |
|---|---|
| Rail + sidebar Esquema | View `Schema` (TreeDataProvider) no container DB Modeling |
| Sidebar Arquivos | View `Files` (a atual "Esquemas DBML", renomeada) |
| Lista de relações | View `Relationships` |
| Titlebar (exportar, tema, menu) | `editor/title` (`navigation` + `…`) e command palette |
| Busca Ctrl+K | Comando "Ir para tabela…" (QuickPick) |
| Editor DBML embutido | Editor de texto nativo ao lado (`vscode.openWith(uri, 'default', Beside)`) |
| Painel de problemas | `DiagnosticCollection` → painel Problems |
| Status bar própria | `StatusBarItem`s (validade, contagem, zoom) |
| Diálogos importar SQL e conectar banco | QuickPick/InputBox/`showOpenDialog`. A senha vai para `SecretStorage` |
| Toggle de tema | Removido. O tema vem do VS Code |
| Tour/guia | Walkthrough nativo (`contributes.walkthroughs`) |

### D6. Edição e undo
- Toda edição feita no diagrama ou no inspector vira um patch textual mínimo, gerado pelo `dbml-wasm`, e segue pelo `apply_patch` atual. O host aplica um `WorkspaceEdit` no `TextDocument`. O **undo/redo nativo** do VS Code cobre tudo e é compartilhado com a aba de texto.
- Mover cartões grava posições no sidecar (`save_layout`), sem tocar no DBML.

### D7. Inspector em duas fases
- **Fase 1:** um painel recolhível à direita, dentro do webview do diagrama, com formulário no padrão do VS Code (rótulo em cima, descrição, `--vscode-input-*`, `--vscode-button-*`).
- **Fase 2:** uma `WebviewViewProvider` "Properties" na Secondary Sidebar. A seleção trafega `diagram → host → properties`, e as edições voltam como `apply_patch` no documento. O painel da fase 1 sai.
- **Decisão final (2026-12-08): sem fallback.** O contêiner `viewsContainers.secondarySidebar` existe desde o VS Code 1.106, então `engines.vscode` subiu de `^1.85.0` para `^1.106.0` e o contêiner `panel` saiu do manifesto. Quem usa uma versão anterior não consegue instalar a extensão (o Marketplace filtra por `engines`). A alternativa, manter o `panel` e deixar o usuário arrastar a view, foi rejeitada pela spec. O rascunho original previa fallback no painel; esta decisão o substitui.

### D8. Atalhos
- **No webview:** os atalhos de canvas (V, H, T, E, F, Ctrl+L, Delete, setas) valem com o foco no diagrama.
- **No `package.json`:** os comandos globais ficam com `when: activeCustomEditorId == dbmodeling.editor`. O webview não captura Ctrl+K, Ctrl+B, Ctrl+E, Ctrl+T nem Ctrl+N.

### D9. Remoção do componente antigo (corte único)
- **Transição:** até o ticket 12, o HTML antigo e o novo convivem, escolhidos por uma constante interna. Não há setting público, e o antigo serve de referência durante a construção.
- **No ticket 12 a remoção é total:**
  - Na extensão saem o HTML antigo, `dist/canvas-web.js` e sua etapa no `esbuild.js`, o uso de `VsCodeTransport`, os tratadores que só o workbench usava (`save_session`, `save_guide_state`, `check_cli`, `git_base`, `acp_command`, `open_file`, `new_file`) e a constante de transição.
  - No `canvas-web` saem `src/transport/vscode-transport.ts` e seu export.
  - O `scripts/sync-build.sh` deixa de copiar o bundle para a extensão.
- **Sem flag de volta ao layout antigo.** Se surgir uma regressão grave, o rollback é publicar a versão anterior da extensão no Marketplace.
- **Alternativa descartada:** manter o workbench antigo atrás de um setting (`dbmodeling.legacyWorkbench`). Ela dobra a superfície de teste e mantém a dependência do `canvas-web` que a ADR 0012 elimina.

### Matriz de paridade (v1)
| Função | v1 | Onde |
|---|---|---|
| Ver diagrama, grupos, enums, arestas | sim | webview |
| Selecionar, mover, pan/zoom, ajustar | sim | webview |
| Nova tabela, novo enum, agrupar, excluir | sim | toolbar + comandos |
| Editar tabela, coluna, índice, enum, nota, cor | sim | inspector |
| Auto-layout, modo foco | sim | toolbar + comandos |
| Exportar DBML, SQL (dialetos), Mermaid, PNG, JPEG, SVG | sim | comandos + `showSaveDialog` |
| Importar SQL DDL | sim | comando + arquivo/clipboard |
| Conectar ao banco (introspecção) | sim | QuickPick/InputBox + SecretStorage |
| Comparar com git HEAD | não (change futura) | — |
| Agente ACP | não (change futura) | — |

## Escopo aceito (entregue além do desenho original)

Itens que a implementação entregou e que o mantenedor aceitou. Não se removem; a spec e os tickets foram ajustados para registrá-los.

- **View Problems na sidebar** (`dbmodeling.problemsView`): lista os diagnósticos do documento ativo; o clique abre o texto na linha, nunca o diagrama.
- **View Connections** (`dbmodeling.connectionsView`): conexões salvas (SecretStorage), com conectar e esquecer. Complementa o fluxo "Conectar ao banco".
- **`dbmodeling.defaultEditor` com padrão `both`**: abre o texto e o diagrama lado a lado. O custom editor segue com `priority: option`, então diffs e conflitos do Source Control continuam em texto. `text` e `canvas` continuam válidos.
- **Publicação:** o `.vsix` sai como ativo da Release e é publicado no Open VSX e, com o segredo `VSCE_PAT`, no Marketplace (`release.yml`).
- **Criar relação arrastando da coluna** e **renomear no cartão** (edição direta do nome), além do inspector.
- **Paridade do Properties com o Desktop:** o inspector cobre propriedades customizadas, Records, colunas herdadas de partials, tabela associativa N:N e seletor de destino da FK, como o Desktop.

## Riscos / Trade-offs

- [Perder funções que a extensão hoje herda do canvas-web] → A matriz de paridade vira checklist do ticket 12. ACP e diff saem conscientemente e ficam documentados no README da extensão.
- [Renderer SVG lento em esquemas grandes] → Culling, um benchmark com 300 tabelas no ticket 03 e plano B em Canvas 2D (D3).
- [Lógica duplicada entre os dois renderers] → Geometria e métricas vêm do `dbml-wasm` (D2). Cada renderer só desenha.
- [API de Secondary Sidebar indisponível em versões antigas] → Resolvido subindo `engines.vscode` para `^1.106.0`, sem fallback no painel (D7).
- [Divergência visual web × extensão] → Intencional (ADR 0012). O núcleo e os comandos semânticos continuam sincronizados.
