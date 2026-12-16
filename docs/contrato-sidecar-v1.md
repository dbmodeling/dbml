# Contrato Público do Sidecar `.dbml.layout.json` (Série `1.x`)

O **DB Modeling** mantém o arquivo `.dbml` 100% puro e compatível com `dbdiagram.io` (ADR-0002). Todo estado visual e de apresentação vive no arquivo sidecar `<arquivo>.dbml.layout.json` ao lado do `.dbml` (ADR-0004).

Este documento define o contrato público da série **`1.x`**. Mudanças incompatíveis só podem ocorrer em uma major `2.0.0`.

---

## 1. Estrutura Canônica (`v1`)

```json
{
  "version": 1,
  "tables": {
    "public.users": { "x": 120, "y": 80 },
    "enum:order_status": { "x": 460, "y": 80 }
  },
  "colors": {
    "public.users": "#589aed"
  },
  "groups": {
    "auth": { "color": "#4eb068", "collapsed": false }
  },
  "edges": {
    "orders.user_id->users.id": { "straight": true, "dx": 0, "dy": 0 }
  },
  "show_lineage": false,
  "detail": {
    "default": "keys_only",
    "tables": {
      "audit_logs": "collapsed",
      "public.users": "full"
    }
  },
  "viewport": {
    "zoom": 1.0,
    "pan_x": 60,
    "pan_y": 60
  }
}
```

## 2. Chaves Oficiais

| Chave | Tipo | Padrão quando ausente | Regras |
|---|---|---|---|
| `version` | `number` (opcional) | `1` | Versão do schema do sidecar. |
| `tables` | `Record<string, { x: number, y: number }>` | `{}` | Coordenadas de mundo de tabelas (`"<schema>.<tabela>"` ou `"<tabela>"`) e enums (`"enum:<nome>"`). Valores não finitos são descartados na leitura. |
| `colors` | `Record<string, string>` | `{}` | Cor hexadecimal (`#rrggbb`) por tabela qualificada. Omitida quando vazia. |
| `groups` | `Record<string, { color?: string, collapsed?: boolean }>` | `{}` | Cor e estado de recolhimento por nome de `TableGroup`. `collapsed` só é gravado quando `true` (`false` é lido como expandido e removido quando o recolhimento daquele documento é regravado); entrada sem `color` nem `collapsed` é removida; nome de grupo inexistente é ignorado na leitura. Omitida quando vazia. |
| `edges` | `Record<string, { straight?: boolean, dx?: number, dy?: number }>` | `{}` | Estilo e deslocamento manual de relações (`"<from_table>.<from_col>-><to_table>.<to_col>"`). |
| `show_lineage` | `boolean` | `true` | Visibilidade das linhas de linhagem (`dep`). Omitida quando `true`. |
| `detail` | `{ default?: DetailLevel, tables?: Record<string, DetailLevel> }` | `default: "full"`, `tables: {}` | Nível de detalhe dos cartões: `"full"`, `"keys_only"` ou `"collapsed"`. `default` é omitido quando `"full"`, overrides iguais a `default` são removidos na normalização e a chave `detail` é removida quando vazia. |
| `viewport` | `{ zoom: number, pan_x: number, pan_y: number }` | auto-fit | Câmera local (não entra na sala colaborativa). |

## 3. Garantias da Série `1.x`

1. **Ordenação determinística:** todos os mapas (`tables`, `colors`, `groups`, `edges`, `detail.tables`) são gravados com chaves ordenadas lexicograficamente (`BTreeMap` em Rust / `.sort()` em TypeScript) para gerar diffs limpos no Git.
2. **Preservação de chaves desconhecidas:** atualizações parciais (por exemplo, salvar apenas posições, estilos, arestas ou `detail`) preservam intactas quaisquer outras chaves desconhecidas presentes na raiz do objeto JSON, garantindo compatibilidade direta entre versões `1.x`.
3. **Proteção contra sobrescrita de arquivo corrompido:** se o sidecar existente não for um objeto JSON válido (por exemplo, `[]`), a gravação retorna erro e não sobrescreve o arquivo.
4. **Compatibilidade retroativa de `detail` legado:** arquivos antigos com mapa plano `{ "<tabela>": "keys" | "header" }` (incluindo uma tabela chamada `"tables"`) continuam sendo lidos normalmente (`"keys"` → `"keys_only"`, `"header"` → `"collapsed"`) e convertidos ao formato canônico na próxima gravação.
5. **Escrita atômica:** toda gravação em disco usa arquivo temporário no mesmo diretório, `fsync` e `rename` atômico.
