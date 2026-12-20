# Spec Delta

## Purpose
Definir como o usuário cria uma relação arrastando de uma coluna no canvas, com o mesmo resultado em Desktop, Web e VS Code.

## ADDED Requirements

### Requirement: Soltar numa coluna cria a relação para essa coluna
O sistema SHALL criar a relação da coluna de origem para a coluna sobre a qual o usuário soltou, em Desktop, Web e VS Code, sem criar coluna nova.

#### Scenario: Destino sem coluna id
- **WHEN** o usuário arrasta de `pedidos.cliente_ref` e solta sobre a coluna `clientes.cliente_id`, numa tabela sem coluna `id`
- **THEN** o DBML ganha `Ref: pedidos.cliente_ref > clientes.cliente_id` e o linter não acusa erro

#### Scenario: Destaque durante o arraste
- **WHEN** o usuário arrasta de uma coluna e passa o ponteiro sobre uma coluna de outra tabela
- **THEN** essa coluna fica destacada e a dica "solte na coluna de destino" aparece, como no Desktop

#### Scenario: Relação que já existe
- **WHEN** o usuário solta numa coluna já ligada à coluna de origem por uma `Ref` (de topo ou inline)
- **THEN** o DBML não muda

### Requirement: Soltar fora de uma coluna usa a PK única
O sistema SHALL usar a chave primária do destino quando a soltura não cair sobre uma coluna, e SHALL recusar com aviso quando não houver uma PK de uma coluna só.

#### Scenario: Soltar no cabeçalho com PK única
- **WHEN** o usuário solta sobre o cabeçalho de uma tabela cuja PK é só `codigo`
- **THEN** a relação aponta para `codigo`

#### Scenario: Destino sem PK única
- **WHEN** o usuário solta sobre o cabeçalho de uma tabela sem PK ou com PK composta
- **THEN** nenhuma relação é criada e aparece um aviso explicando que é preciso soltar numa coluna

### Requirement: Autorrelação por arraste é recusada
O sistema MUST NOT criar relação por arraste quando a origem e o destino são a mesma tabela.

#### Scenario: Soltar na própria tabela
- **WHEN** o usuário arrasta de uma coluna e solta na mesma tabela
- **THEN** nenhuma relação é criada

### Requirement: Desfazer em um passo
O sistema MUST desfazer a relação criada por arraste com um único Undo.

#### Scenario: Undo após o arraste
- **WHEN** o usuário cria uma relação por arraste e aciona Undo uma vez
- **THEN** o DBML volta ao estado anterior ao arraste
