# Contrato Público da CLI `dbml` (Série `1.x`)

Este documento define a interface pública estável da CLI `dbml` na série **`1.x`** (subcomandos, flags, variáveis de ambiente e códigos de saída). Mudanças incompatíveis só podem ocorrer em uma major `2.0.0`.

---

## 1. Subcomandos Estáveis

| Subcomando | Uso | Descrição |
|---|---|---|
| `run` | `dbml run [FILE] [FLAGS]` | Inicia o servidor local (HTTP + WebSocket) e abre o canvas interativo no navegador. Sem `FILE`, usa o último alvo da sessão ou o diretório atual. |
| `serve` | `dbml serve [FILE] [FLAGS]` | Alias estável de `dbml run`. |
| `export` | `dbml export <FILE> [--format sql] [--dialect <D>] [--with-records] [-o <OUT> [--force]]` | Exporta DBML para SQL DDL (`postgres`, `mysql`, `sqlite`, `sqlserver`, `oracle`). Sem `-o`, escreve em `stdout`. |
| `docs` | `dbml docs <FILE> [--format html\|md] [-o <OUT> [--force]] [--title <T>]` | Gera documentação estática navegável em HTML ou Markdown. |
| `diff` | `dbml diff <OLD> (<NEW> \| --against <URL>) [--format text\|json\|sql] [--dialect <D>] [--rename OLD=NEW]... [--down] [--schema <S>]... [--password-stdin] [--tls <M>]` | Compara dois `.dbml` ou um `.dbml` contra um banco ao vivo (somente leitura) e opcionalmente gera scripts SQL de migração `up`/`down`. |
| `import` | `dbml import (<FILE> --dialect <D> [--into <BASE.dbml>] \| --url <URL>) [...]` | Importa SQL DDL ou o catálogo de um banco ao vivo (somente leitura) para DBML puro. `--into` informa um documento base: FKs para as tabelas dele viram `Ref` (as tabelas do base não são repetidas na saída). |
| `relay` | `dbml relay [FLAGS]` | Inicia o servidor relay WebSocket para salas colaborativas com criptografia ponta a ponta (E2EE). |

### Flags de Rede e Segurança (`run` / `serve`)
- `-p, --port <PORT>` (padrão `3000`)
- `--host <HOST>` (padrão `127.0.0.1`)
- `--no-open` (não abre navegador automaticamente)
- `--no-watch` (desativa observação de alterações externas em disco)

### Variáveis de Ambiente Suportadas
- `DBML_PASSWORD`: senha de conexão para `dbml import --url` e `dbml diff --against`, evitando expor credenciais na linha de comando ou no histórico do shell (alternativa: `--password-stdin`).

---

## 2. Matriz Oficial de Códigos de Saída (*Exit Codes*)

| Código | Constante | Significado |
|---|---|---|
| `0` | `EXIT_SAME` | Execução bem-sucedida. Em `dbml diff`, indica que **não há diferenças físicas** no banco (em `--format sql`, o script `up` é vazio). Notas, cores e aliases aparecem em `text`/`json`, mas não alteram o código `0`. |
| `1` | `EXIT_DIFFERENT` | Em `dbml diff`, indica que **existem diferenças físicas** (compatível com o `diff` POSIX). |
| `2` | `EXIT_ERROR` | Erro de leitura, sintaxe DBML, argumentos inválidos, falha de conexão ou banco/dialeto não suportado. |

## 3. Garantias da Série `1.x`

1. **Estabilidade de subcomandos e flags:** nenhum subcomando ou flag listada neste documento será removida ou renomeada na série `1.x`; novas flags serão sempre opcionais com valor padrão retrocompatível.
2. **Estabilidade de `stdout`/`stderr`:** saídas estruturadas (`--format json`, `--format sql`, `export`, `docs`, `import`) vão para `stdout`; mensagens de diagnóstico/erro vão para `stderr`.
3. **Sem escrita em banco:** `dbml import --url` e `dbml diff --against` executam exclusivamente consultas de leitura no catálogo do banco.
