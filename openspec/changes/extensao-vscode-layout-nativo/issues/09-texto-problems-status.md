# 09: Texto ao lado, Problems e status bar

Status: pronto-para-agente
Onda: 3 (depende de 03)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/workbench-nativo`)

## Escopo
- "Abrir DBML ao lado": `vscode.commands.executeCommand('vscode.openWith', uri, 'default', ViewColumn.Beside)`. A sincronia já vem do `CustomTextEditor` (mesmo `TextDocument`). Garantir que a mudança externa (`externalChange`) re-renderiza sem perder seleção nem viewport.
- `DiagnosticCollection` `dbmodeling` alimentada pela mensagem `diagnostics` (linha e coluna convertidas de UTF-16), limpa ao fechar o documento.
- Status bar, com diagrama ativo: validade (`$(check) Modelo válido` / `$(error) N`, comando abre o Problems), `N tabelas · M refs` e `Zoom X%` (comando abre QuickPick de zoom: 50/75/100/150/Ajustar). O item atual "$(database) DB Modeling" só aparece sem diagrama ativo.

## Aceite
- Testes: `diagnostics` → `DiagnosticCollection` com ranges corretos, `status` → textos dos itens, e troca de editor esconde e mostra os itens.

## Verificação
```bash
cd vscode-extension && npm test
```
