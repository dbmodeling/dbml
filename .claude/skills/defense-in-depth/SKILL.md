---
name: defense-in-depth
description: Validação em profundidade — ao corrigir um bug causado por dado inválido (ou ao escrever código que recebe dado externo: download, arquivo, rede, IPC, DBML do usuário), validar em todas as camadas por onde o dado passa, para tornar o bug estruturalmente impossível. Use junto com diagnosing-bugs na correção e em todo código que toca disco, rede ou processos.
---

<!-- Adaptada de obra/superpowers (skills/systematic-debugging/defense-in-depth.md, commit 522986d, licença MIT em LICENSE), mapeada para os crates do DB Modeling. -->

# Validação em profundidade

Quando um bug vem de dado inválido, validar em um ponto só parece suficiente. Mas esse
ponto é contornado por outro caminho de código, por uma refatoração ou por um mock.

**Princípio:** validar em **toda** camada por onde o dado passa. Tornar o bug impossível,
não só corrigido.

## As quatro camadas

### 1. Entrada (fronteira)
Rejeitar o que é obviamente inválido onde o dado entra: parse de JSON/DBML, resposta HTTP,
mensagem WebSocket/IPC, argumento da CLI, arquivo do disco. Tipos fortes (`enum`, newtype)
em vez de `String` solta; `Result` com erro descritivo, nunca `unwrap` em dado externo.

```rust
pub struct Sha256Hex(String);

impl Sha256Hex {
    pub fn parse(raw: &str) -> Result<Self, AcpError> {
        if raw.len() != SHA256_HEX_LEN || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AcpError::Protocol(format!("sha256 inválido: `{raw}`")));
        }
        Ok(Self(raw.to_ascii_lowercase()))
    }
}
```

### 2. Regra de negócio
Garantir que o dado faz sentido **para esta operação** (versão existente, plataforma
suportada, tamanho dentro do limite, caminho relativo que não escapa do destino).

### 3. Guardas de ambiente
Impedir operações perigosas no contexto: escrita só dentro do diretório de cache/projeto
(`fs_guard`), escrita atômica (arquivo temporário + `rename`), testes nunca tocando o
`$HOME` real (usar `tempfile`), nada de seguir symlink/`..` ao extrair arquivos.

### 4. Instrumentação
Registrar contexto para investigar quando as outras camadas falharem: `tracing::debug!`
/ `warn!` com campos estruturados (URL, tamanho, caminho, versão) antes da operação
arriscada. Sem segredos nos logs.

## Onde fica cada camada neste projeto

| Camada | Exemplos |
|---|---|
| Entrada | `dbml-syntax` (CST), DTOs `serde` em `acp-client`/`updater`, mensagens WS em `crates/cli`, ponte `dbml-wasm`, handlers em `packages/canvas-web` e `vscode-extension` |
| Negócio | `dbml-analysis` (linter semântico), `dbml-edit` (patch só se o CST permitir), política de versão/URL em `updater` |
| Ambiente | `acp-client::fs_guard`, escrita atômica da CLI, Restart Manager no `auto-update-helper`, cofre (`keyring`) |
| Instrumentação | `tracing` nos crates Rust; `console` só atrás de constante de debug no front |

## Como aplicar

1. **Rastrear o fluxo:** de onde vem o valor ruim e onde é usado.
2. **Mapear os pontos de passagem:** listar cada função/crate por onde ele atravessa.
3. **Validar em cada camada:** entrada, negócio, ambiente, instrumentação.
4. **Testar cada camada isoladamente:** contornar a camada 1 no teste e verificar que a 2
   pega; idem para a 3.

Limites, tamanhos e prazos usados nas validações vão em constantes nomeadas
(`constants.rs` / `constants.ts`), nunca números soltos.

**Não parar em um ponto de validação.** Cada camada pega casos que as outras deixam passar.
