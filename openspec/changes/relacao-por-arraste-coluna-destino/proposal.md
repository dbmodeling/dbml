# Proposta: relação por arraste aponta para a coluna de destino

Issue: dbmodeling/dbml#307 (substitui a #274, fechada por engano). Decisão do mantenedor (20/12/2026): consertar antes da v1.

## Por quê

Arrastar da alça de uma coluna até outra tabela não criava a relação para a coluna escolhida. Na Web (`dbml run` e demo), o código mandava `to_col: 'id'` fixo. Se o destino não tem `id` (PK `user_id`, chave composta), o DBML gerado aponta para uma coluna que não existe e o linter acusa erro.

A issue partia da premissa de que o Desktop estava certo. Não estava: as três modalidades chegavam em `dbml_edit::link_tables(texto, origem, destino)`, que ignora as duas colunas, cria uma coluna `id_<origem>` na tabela de destino e liga essa coluna à PK da origem (ou a `id`, se a origem não tem PK). No Desktop, `table_at` ainda inventava a coluna de destino (PK, primeira coluna ou `"id"`), e o handler descartava as colunas. No VS Code, `onLink` chamava `addRef(from.table, target.table)` com `from_col` e `to_col` vazios. Só a dica do Desktop ("solte na coluna de destino") dizia o comportamento certo.

## O que muda

- Núcleo: `dbml_edit::link_columns(texto, (origem, coluna), (destino, Option<coluna>))` cria `Ref: origem.coluna > destino.coluna` com um patch textual mínimo. Não cria coluna. Sem coluna de destino, usa a PK do destino só se ela tiver uma coluna; sem PK, com PK composta, com autorrelação ou com tabela/coluna inexistente, devolve `LinkError` e não muda nada. Uma Ref igual que já existe (em qualquer sentido, inline ou não) não é duplicada.
- Wasm: `AddRef` com `from_col` preenchido usa `link_columns` (`to_col` vazio = sem coluna) e devolve o erro como texto. `from_col` vazio continua sendo "Ligar tabela" do inspector do VS Code (`link_tables`).
- Desktop: `table_at`/`link_target` não inventam mais a coluna; soltar no cartão leva `None`. O handler usa `link_columns` e mostra o aviso traduzido (pt/en) quando o núcleo recusa.
- Web: a linha `.row[data-col]` sob o ponteiro na soltura vira `to_col`; durante o arraste, essa linha fica destacada e a dica é a do Desktop. Sai o `'id'` literal. A recusa sai por toast.
- VS Code: `addRef` recebe `from.column` e `target.column`; a recusa vira aviso no pé do canvas. O destaque da linha já existia (`setLinkTarget`).
- `assets/product-guide.json` (passo `canvas`, pt/en): "até a coluna de destino".

## Capabilities

### Capabilities novas
- `canvas/relacao-por-arraste`: criar uma relação arrastando de uma coluna até a coluna de destino, igual em Desktop, Web e VS Code.

### Capabilities modificadas
- (nenhuma; `openspec/specs` ainda não tem spec de canvas)

## Fora de escopo

- Mudar a cardinalidade padrão da relação criada.
- Relação por arraste entre blocos de grupo recolhido (continua recusada com aviso).
- "Ligar tabela" do inspector do VS Code e `link_tables` (continuam criando a coluna FK).

## Impacto

- `crates/core/dbml-edit/src/model/refs.rs`, `api.rs`, `eol.rs` (`Restore` para `Result`); `dbml-analysis` vira dependência normal de `dbml-edit` (PK única e Refs já existentes vêm do modelo analisado).
- `crates/dbml-wasm/src/commands.rs`.
- `crates/app/src/canvas/{layout_routing,input,mod}.rs`, `crates/app/src/shell/documents.rs`, `crates/app/src/constants.rs`, `crates/app/src/i18n/catalog.rs`.
- `packages/canvas-web/src/workbench/{canvas-controller,chrome-view,world-view,state}.ts`, `constants.ts`, `i18n.ts`, `workbench-css.ts`.
- `vscode-extension/webview/{main,commands,constants}.ts`.
- `assets/product-guide.json`.
