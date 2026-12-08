# 10: Inspector fase 1 (dentro do webview)

Status: pronto-para-agente
Onda: 4 (depende de 06)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/diagrama-webview`, D7)
Agente: `implementador` escalado para Opus `medium` (`dbml-edit`).

## Escopo
- Painel Properties recolhível à direita (largura salva no estado do webview). Formulário no padrão do VS Code: rótulo em cima, descrição curta, `--vscode-input-*`, `--vscode-button-*`, raio 2.
- **Tabela:** nome, grupo, cor do cabeçalho (paleta), nota, lista de colunas.
- **Coluna:** nome, tipo, flags PK/FK/NN/UQ, default, check, nota.
- **Índice**, **enum** (valores) e **ref** (ações on delete/update).
- Cada alteração vira patch mínimo via `dbml-wasm`.
- Estado vazio igual ao da tela 3 do protótipo: texto de ajuda, botão "Nova tabela" e link "Importar SQL DDL".
- Navegação por teclado completa, rótulos ARIA, e o inspector segue com a seleção.

## Aceite
- Testes: cada campo gera o patch esperado e preserva comentários num fixture com comentários. Estado vazio aparece sem seleção.

## Verificação
```bash
cd vscode-extension && npm test
```
