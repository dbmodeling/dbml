# 02: `dbml-wasm` expõe métricas, paleta e rotas

Status: pronto-para-agente
Onda: 1
OpenSpec: `openspec/changes/extensao-vscode-layout-nativo/` (D2)

## Contexto
As métricas `CARD_W`, `HEADER_H`, `ROW_H`, `GROUP_PAD`, a paleta `TABLE_COLORS`, `compute_diagram_positions` e o roteamento ortogonal vivem em `crates/core/layout`. O webview novo não pode duplicar constantes (zero magic numbers).

## Escopo
- Verificar o que `crates/dbml-wasm` já exporta. Exportar o que faltar: `layout_metrics()` (objeto com as métricas e as métricas de enum), `table_colors()` e uma função de rotas de arestas que devolva segmentos/caminho SVG dado esquema e posições.
- Sem mudar a semântica de `layout`. Só a ponte Wasm (ADR-0005 intacta).
- Rodar `./scripts/sync-build.sh` (o núcleo mudou).

## Aceite
- Testes Rust da ponte cobrem os novos exports. O bundle Wasm da extensão e o da CLI ficam regenerados e iguais.

## Verificação
```bash
cargo test -p dbml-wasm && ./scripts/sync-build.sh
```
