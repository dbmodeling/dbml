# Checklist manual — extensão VS Code com layout nativo

Verificação manual no VS Code real antes da publicação (Windows e macOS testados pelo mantenedor).

## 1. Matriz de paridade (v1)
- [ ] Ver diagrama com tabelas, grupos, enums e arestas ortogonais.
- [ ] Selecionar, arrastar cartões (grava só `.layout.json`), pan/zoom, ajustar à tela (`Shift+1`).
- [ ] Nova tabela, novo enum, agrupar seleção, excluir seleção (pela barra e pela Command Palette).
- [ ] Editar tabela (nome, grupo, cor, nota), coluna (nome, tipo, PK/FK/NN/UQ, default, check, nota), índice, enum e ref (cardinalidade, on delete/update) no Properties — preservando comentários e com Undo/Redo compartilhado (`Ctrl+Z`).
- [ ] Auto-layout e modo foco.
- [ ] Exportar DBML, SQL (dialetos), Mermaid, PNG, JPEG e SVG.
- [ ] Importar SQL DDL (arquivo `.sql` e área de transferência).
- [ ] Conectar ao banco (introspecção via CLI `dbml`, senha salva no `SecretStorage`).

## 2. Temas e acessibilidade
- [ ] Tema Claro (`Light Modern`): contraste legível em cartões, bordas, arestas, barra e Properties.
- [ ] Tema Escuro (`Dark Modern`): contraste legível e alinhado ao protótipo.
- [ ] Alto Contraste Escuro (`Dark High Contrast`): bordas e foco usam `contrastBorder` / `contrastActiveBorder`.
- [ ] Alto Contraste Claro (`Light High Contrast`): bordas e foco legíveis.
- [ ] Navegação por teclado: setas entre cartões, `Tab` nos campos de Properties, `Esc` limpa seleção.
- [ ] Atalhos do VS Code preservados com foco no diagrama: `Ctrl+K`, `Ctrl+B`, `Ctrl+E`, `Ctrl+T`, `Ctrl+N`.

## 3. Integração nativa com o VS Code
- [ ] Views **Schema**, **Relationships** e **Files** na Activity Bar; clique na árvore revela no diagrama e vice-versa.
- [ ] **Abrir DBML ao lado**: edição no texto atualiza o diagrama sem salvar; edição no diagrama atualiza o texto.
- [ ] **Problems**: erro de sintaxe ou ref inválida aparece no painel Problems com linha/coluna e na Status Bar (`$(error) N`).
- [ ] **Status Bar**: exibe validade, contagem de tabelas/refs e zoom (clique abre QuickPick de zoom).
- [ ] **Ir para tabela…** (`Ctrl+Alt+G` / `Cmd+Alt+G`; não é `Ctrl+Shift+O`, que é o "Go to Symbol in Editor" do VS Code): lista tabelas do esquema ativo e centraliza a escolhida.
- [ ] **Walkthrough** "Primeiros passos no DB Modeling" abre sem links quebrados.

## 4. Desempenho
- [ ] Esquema com ~300 tabelas: abertura fluida (< 2s) e pan sem engasgos no paint real do SVG.
