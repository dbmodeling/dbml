# Proposta: Extensão VS Code com layout nativo e componente próprio

## Por quê

Hoje a extensão VS Code embute uma cópia do workbench do `packages/canvas-web`, o mesmo do servidor da CLI. Dentro do VS Code isso traz uma titlebar própria, um rail de 11 ícones sem rótulo, uma barra de status própria, um editor DBML embutido e uma paleta de cores fixa com acento laranja, sem relação com o tema do usuário. A extensão duplica a UI nativa (Activity Bar, abas, command palette, Problems, status bar) e contraria as diretrizes de UX do VS Code: usar webviews só quando nada nativo serve, fazer todo elemento seguir o tema e não repetir funcionalidade existente.

O protótipo aprovado pelo mantenedor (Figma `DB Modeling — VS Code Extension Rebrand`, página **Screens**, telas 1 a 3) mostra a extensão integrada ao VS Code. A extensão dbdiagram (fev/2026) segue o mesmo caminho, com texto DBML e diagrama lado a lado.

## O que muda

- A extensão ganha um **componente de webview próprio** (`vscode-extension/webview/`) que desenha **só o diagrama** e uma barra de ferramentas compacta, com as cores do tema do VS Code (`--vscode-*`). Ela **deixa de empacotar e montar o `canvas-web`** (`dist/canvas-web.js`, `mountWorkbench`).
- Tudo o que não é diagrama passa para a UI nativa:
  - Views em árvore **Schema**, **Relationships** e **Files** no container da Activity Bar.
  - Comandos no `editor/title` e na command palette.
  - Texto DBML no editor de texto nativo, lado a lado com o diagrama.
  - Diagnósticos no painel **Problems**.
  - Itens na **status bar**.
  - Importar SQL e conectar ao banco por QuickPick/InputBox.
- O inspector (Properties) é entregue em duas fases. Na fase 1 ele fica no webview do diagrama, com formulário no estilo do VS Code. Na fase 2 ele vira uma webview view na **Secondary Sidebar**.
- **Remoção do componente antigo:**
  - Saem da extensão o bundle `canvas-web.js`, o HTML que chama `mountWorkbench`, o `VsCodeTransport` e os tratadores de mensagem que só ele usava.
  - Sai do `canvas-web` o `VsCodeTransport`, que fica sem uso. A CLI Web não é afetada.
  - Não fica nenhuma flag para voltar ao layout antigo.
- O núcleo (`dbml-wasm`: parse, layout e patches de `dbml-edit`) continua sendo a única lógica compartilhada. O sidecar `.dbml.layout.json` e os patches textuais mínimos não mudam.

## Capabilities

### Capabilities novas
- `vscode/diagrama-webview`: componente de webview da extensão que desenha e edita o diagrama, com tema do VS Code, barra compacta e inspector (fase 1).
- `vscode/workbench-nativo`: integração com a UI nativa do VS Code: views em árvore, comandos e menus, texto lado a lado, status bar, Problems, fluxos nativos de importar/conectar/exportar e Properties na Secondary Sidebar (fase 2).
- `vscode/protocolo-host`: contrato de mensagens entre o extension host e os webviews da extensão.

### Capabilities modificadas
<!-- Nenhuma: CLI Web e Desktop não têm specs alteradas. -->

## Fora de escopo

- **CLI Web (`dbml run`) e Desktop (`crates/app`)** continuam iguais entre si e ao layout atual. O `packages/canvas-web` só perde o `VsCodeTransport`, que fica sem uso; o comportamento dele não muda.
- Painel do agente ACP e comparação com git HEAD dentro da extensão. Os dois ficam para uma change futura. Até lá a extensão não os oferece.
- Nova marca (nome, logo). Continua "DB Modeling" com `media/mark.svg`.
- Mudanças em sintaxe DBML, `dbml-edit`, `layout` ou no formato do sidecar.

## Impacto

- **Código:** `vscode-extension/` (novo `webview/`, `customEditor.ts`, `activation.ts`, `constants.ts`, novos providers, `package.json` contributes, `esbuild.js`). `scripts/sync-build.sh` deixa de copiar o bundle do canvas-web para a extensão.
- **ADR:** nova `openspec/adr/0012-extensao-vscode-ui-nativa.md`, uma exceção à regra de sincronia das 3 modalidades (mesmo padrão da ADR 0010). O ajuste do `CLAUDE.md` é proposto no ticket 12 e depende do OK do mantenedor.
- **Riscos:**
  - Regressão de funcionalidades que hoje a extensão herda do canvas-web. Mitigação: matriz de paridade no `design.md`.
  - Desempenho do novo renderer em esquemas grandes. Mitigação: culling por viewport e meta de 300 tabelas.
  - Divergência visual entre extensão e web, que é intencional.
