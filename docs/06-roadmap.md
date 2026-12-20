# 06 — Roadmap

Escopo fixo: modelagem visual + DBML; export PNG, JPEG e Mermaid. Alvos: Windows e Ubuntu.

## Fase 0 — Spikes (validar riscos antes de arquitetar)
Protótipos descartáveis, cada um respondendo uma pergunta:

1. **GPUI nos alvos**: hello world com `gpui-kit` rodando no **Ubuntu** (Wayland e X11),
   no **Windows** nativo e, se possível, no WSLg para o dia a dia do desenvolvimento (R1).
2. **Canvas**: 500 "tabelas" com zoom/pan/arrastar a 120 fps; arestas bezier; LOD (R2).
3. **Editor**: editor do `gpui-component` com highlight DBML via tree-sitter e
   diagnósticos/completion injetados por nós (R3).
4. **Round-trip**: parser mínimo `logos`+`rowan` com um comando `AddColumn` gerando
   patch textual que preserva comentários (R4).
5. **Export**: cena simples → SVG → PNG/JPEG com `resvg` usando a mesma fonte do app,
   comparada lado a lado com o canvas (R8).

## Fase 1 — Fundação (sem UI rica)
- Workspace de crates, CI com matriz Windows + Ubuntu (fmt, clippy, nextest).
- `schema`, `dbml-syntax`, `dbml-analysis` com cobertura DBML do MVP.
- Corpus de testes + conformidade com `dbml-rs`.
- CLI de desenvolvimento: `dbm check arquivo.dbml`, `dbm mermaid arquivo.dbml`.

## Fase 2 — MVP visual
- Janela com dock: editor | canvas | inspector.
- Canvas: render de tabelas e refs, pan/zoom, mover, seleção, auto-layout básico.
- Sincronização texto → canvas ao vivo; diagnósticos.
- Sidecar de layout; abrir/salvar; autosave.

## Fase 3 — Modelagem só por UI
- Criar/editar tabelas, colunas, tipos, flags, refs, enums inline.
- `dbml-edit` (UI → patch textual mínimo); undo unificado.
- Command palette, Ctrl+P, atalhos, inferência por nome.

## Fase 4 — Export e polimento
- `scene` + `export`: PNG (transparente/escala), JPEG (qualidade), Mermaid `erDiagram`
  com aviso de perdas; painel de export com preview; copiar para a área de transferência.
- Views, TableGroups, focus mode, minimap, temas claro/escuro.
- Roteamento ortogonal de arestas; auto-layout de qualidade.
- Instaladores: MSI/NSIS (Windows), `.deb`/AppImage (Ubuntu).

## Futuro (não comprometido)
- Export SVG (sai quase de graça do pipeline de imagem).
- Documentação gerada (HTML estilo dbdocs).
- LSP standalone para DBML (reaproveitando `dbml-analysis`) para VS Code/Zed.
- Colaboração (CRDT), plugins, macOS.


## Estado atual implementado

- **Núcleo Rust puro:** `schema`, `dbml-syntax`, `dbml-analysis`, `dbml-edit` e `layout` implementados com `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, testes unitários, snapshots (`insta`) e `proptest`.
- **3 alvos entregues (`v0.9.0` → preparação `v1.0.0`):** App Desktop (`crates/app`), CLI Web (`crates/cli` / `dbml` com Axum/WebSocket) e Extensão VS Code com layout nativo (`vscode-extension/` + `crates/dbml-wasm` + `packages/canvas-web`), sincronizados por `./scripts/sync-build.sh`.
- **Recursos recentes concluídos:** edição básica no canvas nas 3 telas (copiar/colar, menu de contexto, ordem de colunas, setas/Alt+seta, alinhar/distribuir), níveis de detalhe canônicos (`#15`, `detail: { default, tables }` com sincronia CRDT e controles diretos na barra de status e no inspector), guias inteligentes e snap à grade de `16px` (`#16`, com `Alt` para bypass durante o arrasto), migração SQL (up/down) e drift contra banco ao vivo (`migracao-e-drift`), paridade DBML 2025–2026 (`TablePartial`, propriedades customizadas, `Records`, linhagem `dep`), colaboração ao vivo E2EE (Relay, `dbml relay` e P2P WebRTC) e agentes de IA via ACP.
- **Contratos públicos `1.x` congelados:** especificação canônica do sidecar ([contrato-sidecar-v1.md](contrato-sidecar-v1.md)) e da CLI `dbml` ([contrato-cli-v1.md](contrato-cli-v1.md)) cobertos por testes de contrato.
- **Empacotamento:** Windows (`.exe` Inno Setup), macOS (`.dmg`/`.pkg`), Debian/Ubuntu (`.deb`), Fedora (`.rpm`), extensão VS Code pelo Marketplace, CLI `dbml` embutida no Desktop com auto-update e `scripts/install.sh`.

## Lacunas frente aos concorrentes (levantamento de 2026-12-11)

Cinco changes OpenSpec em `openspec/changes/`, revisados por um revisor sênior de Rust e um de IA/agentes. A ordem abaixo segue as dependências entre eles e evita que duas frentes mexam ao mesmo tempo nos mesmos arquivos. As referências `§N` apontam para o `tasks.md` de cada change.

| Fase | O que entra | Depende de | Pode rodar em paralelo com |
|---|---|---|---|
| **0. Pesquisa e ADRs** (sem código) | <ul><li>`dbml-paridade-2026` §1: sintaxe oficial e corpus</li><li>`servidor-mcp` §1: `rmcp`, VS Code com documento sujo, ADR de segurança</li><li>`import-orm` §1.1: PSL, `schema.rb`, inflector, comandos dos ORMs</li><li>ADR consolidada de exceções de sincronia (`cli-integracao-continua` §1.2 + `import-orm` §1.2)</li></ul> | — | tudo da fase 0 |
| **1. Base compartilhada** | `migracao-e-drift` §2: <ul><li>projeção física;</li><li>`ref_key` normalizado;</li><li>nomes de constraint estáveis (**incompatível**: muda os nomes do export SQL);</li><li>`destructive_changes`;</li><li>matriz de exit codes do `diff`.</li></ul> | — | `cli-integracao-continua` §2 (`check`), §4 (site) e §5 (binários avulsos) |
| **2. Migração e drift** | `migracao-e-drift` §3 a §8 | fase 1 | `cli-integracao-continua` §3 (diff em Markdown), seguido de §6 (Action) |
| **3. CI completa** | `cli-integracao-continua` §3, §6 e §7 | fase 1 (§2.1, §2.4, §2.5 da migração) | fim da fase 2 |
| **4. Servidor MCP** | `servidor-mcp` §2 a §8 | fase 1 (`destructive_changes`); a ferramenta de migração entra depois da fase 2 | `import-orm` §2 a §5 (núcleo e runner, sem UI) |
| **5. Import de ORM** | `import-orm` §2 a §7 | fase 0 | parte núcleo junto da fase 4 |
| **6. Paridade de DBML** | `dbml-paridade-2026` §2 a §8 | fase 0 (corpus), fase 1 (projeção física, para §5.2) e fase 4 concluída | — |

Regras de sequência:
- **`crates/cli/src/diff.rs` e `args/mod.rs`** são tocados por migração (§5), CI (§3) e MCP (adaptador). Uma frente por vez nesses arquivos.
- **`dbml-edit` e o CST** são tocados pelo MCP (§2.2, §3.3), pela migração (§4.5) e pela paridade (§2, §3.3, §4.5). A paridade vem por último, porque muda o lexer e a resolução de colunas sobre a qual o MCP valida. Essas tarefas rodam com Opus medium.
- **`./scripts/sync-build.sh`** roda ao fechar cada fase que toca o núcleo ou o canvas-web.
- **Code review** acumulado (agente `revisor`) só ao fim de cada change, não por tarefa.
