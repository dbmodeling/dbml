# Tarefas

## 0. Núcleo (dbml-edit + dbml-wasm)

- [x] 0.1 Testes em `crates/core/dbml-edit/tests/link_columns.rs` (escritos primeiro): coluna de destino sem `id`, coluna que não é PK, cabeçalho com PK única, sem PK e PK composta (erro), autorrelação (erro), tabela/coluna inexistente (erro), idempotência (Ref de topo e inline) e CRLF
- [x] 0.2 `dbml_edit::link_columns` + `LinkError`; não cria coluna; `link_tables` fica para o "Ligar tabela" do inspector
- [x] 0.3 Wasm `AddRef`: `from_col` preenchido usa `link_columns` (`to_col` vazio = sem coluna) e o erro vira texto; teste em `crates/dbml-wasm/src/tests.rs`

## 1. Web (canvas-web)

- [x] 1.1 Testes no Vitest (`packages/canvas-web/test/link-drag.test.ts`) para soltar numa coluna, no cabeçalho com PK única, no cabeçalho sem PK única e para o destaque (escritos primeiro)
- [x] 1.2 Detectar a linha `.row[data-col]` sob o ponteiro na soltura e usar como `to_col`; sem coluna, o núcleo usa a PK única ou o toast avisa
- [x] 1.3 Destacar a coluna sob o ponteiro e mostrar a dica do Desktop (texto no `i18n.ts`, pt e en)
- [x] 1.4 Tirar o `'id'` literal; autorrelação recusada como no Desktop

## 2. VS Code

- [x] 2.1 `onLink` passa `from.column` e `target.column` para `addRef`; a recusa vira aviso no pé do canvas
- [x] 2.2 Testes do webview para os três casos (`app-link.test.ts` com o parser de mentira e `interaction-wasm.test.ts` com o núcleo real)

## 3. Desktop

- [x] 3.1 `table_at`/`link_target` não inventam a coluna; soltar no cartão leva `None`
- [x] 3.2 Handler de `CreateRef` usa `link_columns` e mostra o aviso (i18n pt/en) quando o núcleo recusa

## 4. Fechamento

- [x] 4.1 Atualizar o passo `canvas` em `assets/product-guide.json` ("até a coluna de destino")
- [x] 4.2 `./scripts/sync-build.sh` verde
- [ ] 4.3 Conferir na tela em Desktop, Web e VS Code (manual)
