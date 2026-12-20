# 07: Views Schema, Relationships e Files

Status: pronto-para-agente
Onda: 3 (depende de 03)
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (spec `vscode/workbench-nativo`)

## Atualização (ticket C de `.scratch/vscode-figma-gaps/`): a view Files saiu
A view **Files** foi **removida** do container: saíram `dbmodeling.workspaceView`, o provider, o watcher e o comando `dbmodeling.refresh`. A lista de `.dbml` só duplicava o Explorer. O conteúdo virou a ação "Abrir DB Modeling" (`dbmodeling.openWorkbench`): abre o `.dbml` ativo; sem ele, uma QuickPick ordenada por caminho no workspace; sem nenhum `.dbml`, oferece criar um esquema ou abrir o exemplo. "Novo esquema" e "Abrir um .dbml" seguem nos welcomes de Schema e Problems. As menções a Files abaixo ficam como histórico. Justificativa completa no `HANDOFF.md`, seção "Ticket C".

## Contexto
Hoje existe só `dbmodeling.workspaceView` ("Esquemas DBML", `activation.ts:10,104`, `package.json:107-122`).

## Escopo
- `SchemaTreeProvider`: Grupos → Tabelas (descrição: nº de colunas), Tabelas sem grupo, Enums, a partir do último `outline` do editor ativo. Ações da view: Nova tabela, Filtrar, Recolher tudo.
- `RelationshipsTreeProvider`: `orders.user_id → users.id`. O clique envia `reveal { kind: 'ref' }`.
- ~~Renomear "Esquemas DBML" para **Files**~~ (removido, ver a atualização acima). Ordem no container: Schema, Relationships (depois entraram Problems e Connections). Ícone (codicon) em todas as views.
- Welcome view da Schema sem diagrama ativo: links "Abrir um arquivo .dbml" e "Novo esquema".
- Sincronia: o clique na árvore envia `reveal`, e `selection_changed` faz `TreeView.reveal(item, { select: true, focus: false })`.
- Strings via `package.nls*.json` (pt-BR e en).

## Aceite
- Testes com `vscode-mock`: árvore construída de um `outline` fixture, troca de editor ativo atualiza a árvore, e clique gera `reveal`.

## Verificação
```bash
cd vscode-extension && npm test
```
