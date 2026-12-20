# 11: Importar SQL, conectar ao banco e exportar via UI nativa

Status: pronto-para-agente
Onda: 4 (depende de 03 e 04)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/workbench-nativo`, D5)

## Contexto
Hoje os diálogos são HTML dentro do workbench (`connect-dialog.ts`, `import-dialog.ts` do canvas-web). O host já trata `introspect`, `test_connection`, `export_file`. A conexão fica desativada em workspace não confiável ou virtual. Isso continua valendo e precisa de mensagem clara.

## Escopo
- **Importar SQL DDL:** QuickPick de origem (arquivo via `showOpenDialog` ou clipboard), depois QuickPick de dialeto (5 dialetos). O DDL convertido entra como patch, sem sobreposição (regra atual de append).
- **Conectar ao banco:** QuickPick do dialeto e **uma única string de conexão** num InputBox com `password: true` (validada ao digitar; SQLite usa `showOpenDialog`). **Decisão tomada na implementação:** os campos em etapas (driver, host, porta, banco, usuário, senha) ficaram de fora; uma string só é mais curta e é o que o núcleo introspecta. O segredo vai em `SecretStorage` e os metadados sem segredo em `globalState` (view Connections). Em workspace não confiável, a mensagem explica o motivo e oferece "Gerenciar confiança".
- **Exportar:**
  - DBML, SQL (dialeto) e Mermaid `erDiagram` pelo núcleo.
  - Imagem PNG, JPEG ou SVG a partir do SVG do renderer (rasterização no webview e bytes para o host).
  - O destino é escolhido em `showSaveDialog`, com escrita atômica.

## Aceite
- Testes do host para cada fluxo com `vscode-mock` (passos, cancelamento, SecretStorage). Teste do webview: o export SVG é válido e contém todos os cartões.

## Verificação
```bash
cd vscode-extension && npm test
```
