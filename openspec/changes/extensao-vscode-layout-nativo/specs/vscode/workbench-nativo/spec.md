# Spec Delta

## Purpose
Integração da extensão DB Modeling com a UI nativa do VS Code: views em árvore, comandos, editor de texto lado a lado, Problems, status bar e fluxos nativos de importar, conectar e exportar.

## ADDED Requirements

### Requirement: Views nativas no container DB Modeling
O container `dbmodeling-sidebar` da Activity Bar SHALL contribuir as views `Schema` e `Relationships` (mais `Problems` e `Connections`, escopo aceito no `design.md`), todas como Tree Views nativas com ícone. `Schema` SHALL mostrar Grupos → Tabelas, Tabelas sem grupo e Enums do editor de diagrama ativo. `Relationships` SHALL listar as refs. A extensão SHALL NOT contribuir a view `Files` nem a antiga "Esquemas DBML", que só duplicavam o Explorer.

#### Scenario: Árvore acompanha o editor ativo
- **WHEN** o usuário alterna entre dois `.dbml` abertos no editor de diagrama
- **THEN** a view Schema passa a mostrar o esquema do editor ativo

#### Scenario: Sem diagrama ativo
- **WHEN** nenhum editor de diagrama está ativo
- **THEN** a view Schema mostra uma welcome view com os links "Abrir um arquivo .dbml" e "Novo esquema"

#### Scenario: View Files removida
- **WHEN** o manifesto da extensão é inspecionado
- **THEN** não existe a view `dbmodeling.workspaceView` nem o comando `dbmodeling.refresh`

#### Scenario: Abrir DB Modeling sem a view Files
- **WHEN** o usuário executa "DB Modeling: Abrir DB Modeling" (`dbmodeling.openWorkbench`)
- **THEN** o `.dbml` ativo abre no diagrama
- **AND** sem `.dbml` ativo e com vários no workspace, uma QuickPick ordenada por caminho escolhe o arquivo
- **AND** sem nenhum `.dbml`, a extensão oferece criar um esquema ou abrir o exemplo

### Requirement: Sincronia de seleção entre árvore e diagrama
Selecionar uma tabela, enum ou ref na view SHALL selecionar e centralizar o elemento no diagrama. Selecionar no diagrama SHALL revelar e destacar o item na árvore. Itens de árvore SHALL NOT disparar ações destrutivas ao clique.

#### Scenario: Clique na árvore
- **WHEN** o usuário clica em `orders` na view Schema
- **THEN** o cartão `orders` fica selecionado e centralizado no diagrama

#### Scenario: Clique no diagrama
- **WHEN** o usuário seleciona o cartão `users` no diagrama
- **THEN** o item `users` é revelado e selecionado na view Schema

### Requirement: Comandos e menus nativos
Toda ação do diagrama SHALL existir como comando na categoria "DB Modeling", presente na command palette. As ações principais SHALL aparecer no `editor/title` quando `activeCustomEditorId == dbmodeling.editor`: Abrir DBML ao lado, Ajustar à tela e Exportar imagem em `navigation`, e as demais no menu `…`. Atalhos globais SHALL usar cláusula `when`, e o webview SHALL NOT capturar Ctrl+K, Ctrl+B, Ctrl+E, Ctrl+T nem Ctrl+N.

#### Scenario: Ir para tabela
- **WHEN** o usuário executa "DB Modeling: Ir para tabela…"
- **THEN** uma QuickPick lista as tabelas do esquema ativo, e escolher uma a seleciona e centraliza no diagrama

#### Scenario: Atalho do VS Code preservado
- **WHEN** o foco está no diagrama e o usuário pressiona Ctrl+B
- **THEN** o VS Code alterna a Primary Sidebar, e o webview não intercepta a tecla

### Requirement: Texto DBML no editor nativo, lado a lado
O comando "Abrir DBML ao lado" SHALL abrir o mesmo arquivo no editor de texto padrão em `ViewColumn.Beside`. Edições em qualquer um dos lados SHALL aparecer no outro, com undo compartilhado do `TextDocument`.

#### Scenario: Editar o texto atualiza o diagrama
- **WHEN** o usuário adiciona uma coluna a `users` na aba de texto
- **THEN** o cartão `users` no diagrama ganha a coluna após o parse, sem salvar o arquivo

### Requirement: Problems e status bar nativos
Os diagnósticos do DBML SHALL ser publicados numa `DiagnosticCollection` no URI do arquivo. Com um diagrama ativo, a status bar SHALL mostrar validade (`$(check)` ou `$(error) N`, abrindo o Problems), contagem de tabelas e refs, e zoom (abrindo uma QuickPick de zoom).

#### Scenario: Erro de sintaxe
- **WHEN** o DBML ganha uma ref para uma tabela inexistente
- **THEN** o erro aparece no painel Problems com linha e coluna, e o item de validade mostra `$(error) 1`

### Requirement: Fluxos nativos de importar, conectar e exportar
Importar SQL DDL, conectar ao banco e exportar SHALL usar a UI nativa (QuickPick, InputBox, `showOpenDialog` e `showSaveDialog`), sem diálogos modais dentro do webview. Senhas de conexão SHALL ser guardadas em `SecretStorage`.

#### Scenario: Exportar imagem
- **WHEN** o usuário executa "DB Modeling: Exportar imagem…"
- **THEN** uma QuickPick oferece PNG, JPEG e SVG, e um `showSaveDialog` escolhe o destino

#### Scenario: Conectar ao banco
- **WHEN** o usuário executa "DB Modeling: Conectar ao banco…", escolhe o dialeto numa QuickPick e digita **uma única string de conexão** num InputBox com `password: true` (SQLite usa `showOpenDialog` para o arquivo)
- **THEN** a conexão guardada mantém o segredo em `SecretStorage` (nunca o texto da senha em `globalState` ou em mensagens de erro), e o esquema introspectado é entregue como DBML por patch (novo esquema, arquivo ou inserção no ativo)

### Requirement: Properties na Secondary Sidebar
A extensão SHALL contribuir a webview view "Properties" (`dbmodeling.propertiesView`) somente em `viewsContainers.secondarySidebar`, com `engines.vscode` em `^1.106.0` ou maior, e SHALL NOT ter fallback no painel inferior. A view SHALL editar o elemento selecionado no diagrama ativo e mostrar o estado vazio sem seleção. O inspector embutido no webview do diagrama SHALL ser removido.

#### Scenario: Manifesto sem fallback no painel
- **WHEN** o manifesto da extensão é inspecionado
- **THEN** `dbmodeling.propertiesView` está em `viewsContainers.secondarySidebar`, não existe contêiner `panel` para ela e `engines.vscode` é `^1.106.0` ou maior

#### Scenario: Editar pela Secondary Sidebar
- **WHEN** `users` está selecionado e o usuário muda a cor do cabeçalho na view Properties
- **THEN** o patch é aplicado ao documento e o cartão `users` muda de cor no diagrama
