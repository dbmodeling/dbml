# Spec Delta

## Purpose
Componente de webview próprio da extensão VS Code que desenha e edita o diagrama DBML com a aparência e o tema do VS Code, sem depender do `canvas-web`.

## ADDED Requirements

### Requirement: Componente próprio, sem o workbench do canvas-web
O webview do editor customizado `dbmodeling.editor` SHALL carregar apenas o componente `vscode-extension/webview` e o `dbml-wasm`. Ele SHALL NOT carregar `canvas-web.js` nem chamar `mountWorkbench`, e nenhum módulo da extensão SHALL importar `packages/canvas-web`.

#### Scenario: Abrir um arquivo .dbml no diagrama
- **WHEN** o usuário abre `schema.dbml` com o editor DB Modeling
- **THEN** o HTML do webview referencia só `dist/diagram.js` e `dist/dbml-wasm.bundle.js`
- **AND** não existem titlebar, rail, barra de status nem editor DBML próprios dentro do webview

#### Scenario: Guarda de build contra importação do canvas-web
- **WHEN** o build da extensão encontra um import de `packages/canvas-web` em `vscode-extension/`
- **THEN** o teste de build falha com mensagem explicando a ADR 0012

### Requirement: Remoção do componente antigo da extensão
Ao fim da change, a extensão SHALL remover o workbench antigo: `dist/canvas-web.js` e sua etapa no `esbuild.js`, o HTML que chama `mountWorkbench`, o uso de `VsCodeTransport`, os tratadores de mensagens que só ele usava e a constante de transição. Nenhum setting ou flag SHALL reativá-lo.

#### Scenario: Pacote sem o workbench antigo
- **WHEN** `./scripts/sync-build.sh --package` gera o `.vsix`
- **THEN** o pacote não contém `canvas-web.js` nem as strings `mountWorkbench` ou `DbModelingCanvasLib`
- **AND** nenhum código de produção em `vscode-extension/src` referencia `VsCodeTransport` (só os testes de guarda `diagramHtml.test.ts` e `legacyRemoval.test.ts` citam o nome, de propósito, para barrá-lo)

#### Scenario: Tratadores órfãos removidos
- **WHEN** o host da extensão é inspecionado após a remoção
- **THEN** não há tratadores para `save_session`, `save_guide_state`, `check_cli`, `git_base`, `acp_command`, `open_file` nem `new_file`, nem constantes para eles

#### Scenario: Sem caminho de volta escondido
- **WHEN** a extensão é empacotada ao fim da change
- **THEN** não existe setting, constante ou flag que reative o workbench antigo

### Requirement: Limpeza do canvas-web sem afetar a CLI Web
O `canvas-web` SHALL remover o `VsCodeTransport` (`src/transport/vscode-transport.ts`) e seu export, sem alterar o `WebSocketTransport`. O `scripts/sync-build.sh` SHALL NOT copiar mais o bundle do `canvas-web` para a extensão.

#### Scenario: CLI Web intacta após a remoção
- **WHEN** o `VsCodeTransport` é removido do `canvas-web`
- **THEN** `npm test` em `packages/canvas-web` passa sem alterar snapshots, e `dbml run` abre o mesmo workbench de antes

#### Scenario: Build sincronizado sem a cópia para a extensão
- **WHEN** `./scripts/sync-build.sh` roda
- **THEN** o bundle do `canvas-web` vai para a CLI e nada é copiado para `vscode-extension/dist/`

### Requirement: Tema e fontes do VS Code
Toda cor do webview fora das faixas de cabeçalho das tabelas SHALL vir de variáveis `--vscode-*`, por meio de um mapa centralizado de tokens. A UI SHALL usar `--vscode-font-family`, e colunas e tipos SHALL usar `--vscode-editor-font-family`.

#### Scenario: Troca de tema em tempo real
- **WHEN** o usuário troca o tema de cores do VS Code de Dark Modern para Light Modern com o diagrama aberto
- **THEN** fundo, cartões, texto, arestas e seleção mudam sem recarregar o webview
- **AND** nenhuma cor de acento fixa (ex.: `#e56731`) aparece fora da paleta de tabelas

#### Scenario: Alto contraste
- **WHEN** o tema ativo é `vscode-high-contrast`
- **THEN** cartões e controles usam `--vscode-contrastBorder` e o foco usa `--vscode-contrastActiveBorder`

### Requirement: Diagrama em SVG com navegação
O webview SHALL desenhar grupos, tabelas, enums e relações em SVG, usando as posições e rotas calculadas pelo `dbml-wasm` e o sidecar de layout. Ele SHALL suportar seleção, arrastar cartões, pan, zoom e "ajustar à tela", e SHALL manter pan e zoom fluidos com 300 tabelas.

#### Scenario: Abrir ajusta à tela
- **WHEN** um diagrama é aberto pela primeira vez sem viewport salvo
- **THEN** o zoom enquadra todos os cartões, em vez de abrir em escala fixa

#### Scenario: Mover cartão grava só o sidecar
- **WHEN** o usuário arrasta a tabela `users` para outra posição
- **THEN** a nova posição é gravada em `<schema>.dbml.layout.json`
- **AND** o texto DBML não muda

#### Scenario: Esquema grande
- **WHEN** um esquema com 300 tabelas está aberto
- **THEN** cartões fora da área visível não são renderizados e o pan mantém 60 fps na máquina de referência do benchmark

### Requirement: Barra de ferramentas compacta
O webview SHALL exibir uma única barra horizontal no topo do canvas com: Selecionar, Mão | Nova tabela, Novo enum, Agrupar | Auto-layout, Modo foco | Zoom −, percentual, Zoom +, Ajustar. Cada botão SHALL ter rótulo acessível, tooltip com atalho e um comando equivalente na command palette.

#### Scenario: Botão e comando equivalentes
- **WHEN** o usuário clica em Auto-layout na barra ou executa "DB Modeling: Auto-layout" na palette
- **THEN** o mesmo `ActionId` é executado, e a mudança pode ser desfeita com o undo do VS Code quando altera o documento

### Requirement: Edição por patches textuais mínimos
Toda edição feita no webview SHALL ser convertida em patch textual mínimo pelo `dbml-wasm` e enviada ao host. O webview SHALL NOT reescrever o documento inteiro.

#### Scenario: Renomear coluna preserva comentários
- **WHEN** o usuário renomeia a coluna `email` para `email_address` no inspector
- **THEN** o patch altera só esse identificador, e comentários e formatação do arquivo continuam intactos
- **AND** Ctrl+Z na aba do diagrama ou na aba de texto desfaz a renomeação

### Requirement: Inspector no estilo do VS Code (fase 1)
Até a fase 2, o webview SHALL ter um painel Properties recolhível à direita para editar tabela, coluna, índice, enum, nota e cor. O formulário SHALL usar rótulo acima do campo, `--vscode-input-*` e `--vscode-button-*`. Sem seleção, o painel SHALL mostrar texto de ajuda e as ações "Nova tabela" e "Importar SQL DDL".

#### Scenario: Estado vazio
- **WHEN** nada está selecionado no diagrama
- **THEN** o painel Properties mostra a orientação para selecionar uma tabela, o botão "Nova tabela" e o link "Importar SQL DDL"
