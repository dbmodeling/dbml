# 07: Views Schema, Relationships e Files

Status: pronto-para-agente
Onda: 3 (depende de 03)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/workbench-nativo`)

## Contexto
Hoje existe só `dbmodeling.workspaceView` ("Esquemas DBML", `activation.ts:10,104`, `package.json:107-122`).

## Escopo
- `SchemaTreeProvider`: Grupos → Tabelas (descrição: nº de colunas), Tabelas sem grupo, Enums, a partir do último `outline` do editor ativo. Ações da view: Nova tabela, Filtrar, Recolher tudo.
- `RelationshipsTreeProvider`: `orders.user_id → users.id`. O clique envia `reveal { kind: 'ref' }`.
- Renomear "Esquemas DBML" para **Files**, mantendo o provider atual. Ordem no container: Schema, Relationships, Files. Ícone (codicon) em todas as views.
- Welcome view da Schema sem diagrama ativo: links "Abrir um arquivo .dbml" e "Novo esquema".
- Sincronia: o clique na árvore envia `reveal`, e `selection_changed` faz `TreeView.reveal(item, { select: true, focus: false })`.
- Strings via `package.nls*.json` (pt-BR e en).

## Aceite
- Testes com `vscode-mock`: árvore construída de um `outline` fixture, troca de editor ativo atualiza a árvore, e clique gera `reveal`.

## Verificação
```bash
cd vscode-extension && npm test
```
