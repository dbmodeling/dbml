# 08: Comandos, `editor/title`, keybindings e "Ir para tabela"

Status: pronto-para-agente
Onda: 3 (depende de 03 e 06)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/workbench-nativo`, D5, D8)

## Escopo
- Um comando `dbmodeling.<acao>` por `ActionId` relevante, categoria "DB Modeling", títulos via `package.nls*.json`. Cada um envia `run_action` ao diagrama ativo.
- `editor/title`, quando `activeCustomEditorId == dbmodeling.editor`: `navigation` com Abrir DBML ao lado (`$(code)`), Ajustar à tela (`$(screen-full)`) e Exportar imagem (`$(device-camera)`). No menu `…`: Exportar DBML, Exportar código, Auto-layout, Modo foco, Importar SQL, Conectar ao banco, Atalhos.
- `keybindings` com `when` para os comandos globais. Nada que colida com atalhos padrão do VS Code. "Ir para tabela…" usa `Ctrl+Alt+G` / `Cmd+Alt+G` (`Ctrl+Shift+O` é o "Go to Symbol in Editor"; `Ctrl+Alt+G` só existe no VS Code com o terminal focado, onde o `when` do diagrama não vale); o teste de manifesto (`commands.test.ts`) mantém a lista de atalhos proibidos.
- "DB Modeling: Ir para tabela…": QuickPick com as tabelas do `outline`. Escolher uma envia `reveal`.
- IDs de comando e `when` em `constants.ts`, espelhados no `package.json` com teste de consistência (cada comando do manifesto existe em `constants.ts` e vice-versa).

## Aceite
- Teste de consistência manifesto ↔ constantes. Testes: comando → `run_action` correto e QuickPick → `reveal`.

## Verificação
```bash
cd vscode-extension && npm test
```
