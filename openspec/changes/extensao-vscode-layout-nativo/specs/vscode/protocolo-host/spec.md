# Spec Delta

## Purpose
Contrato tipado de mensagens entre o extension host do DB Modeling e os webviews da extensão (diagrama e Properties), com nomes centralizados em constantes.

## ADDED Requirements

### Requirement: Mensagens tipadas e centralizadas
Todo tipo de mensagem entre host e webviews SHALL ser declarado uma única vez em `vscode-extension/shared/protocol.ts`, com tipos TypeScript compartilhados pelo host e pelo webview, e SHALL NOT aparecer como string literal fora desse módulo.

#### Scenario: Tipo desconhecido
- **WHEN** o host recebe uma mensagem com `command` fora do protocolo
- **THEN** a mensagem é ignorada e registrada no canal de saída "DB Modeling", sem lançar exceção

### Requirement: Discriminante por direção
O discriminante da mensagem SHALL depender da direção: o webview (diagrama e Properties) SHALL enviar ao host o campo `command`, e o host SHALL enviar ao webview o campo `type`. Os dois nomes SHALL ser constantes em `vscode-extension/shared/protocol.ts` (`DIAGRAM_COMMAND` para `command` e `DIAGRAM_EVENT` para `type`). Onde esta spec diz que o host "recebe uma mensagem com `type`", leia-se o campo `command` das mensagens vindas do webview.

#### Scenario: Direção e discriminante
- **WHEN** o diagrama envia `selection_changed` ao host e o host envia `reveal` ao diagrama
- **THEN** a primeira mensagem traz `command: 'selection_changed'` e a segunda traz `type: 'reveal'`

### Requirement: Mensagens do host para o diagrama
O host SHALL poder enviar ao webview do diagrama: `init` e `update` (texto e sidecar), `run_action { id }`, `reveal { kind, name }` e `set_zoom { value | 'fit' }`. O webview SHALL executar `run_action` com o mesmo código usado pela barra e pelos atalhos.

#### Scenario: Comando da palette
- **WHEN** o usuário executa "DB Modeling: Auto-layout"
- **THEN** o host envia `run_action { id: 'Relayout' }` ao diagrama ativo e o diagrama reorganiza os cartões

### Requirement: Mensagens do diagrama para o host
O webview do diagrama SHALL enviar ao host `outline { groups, tables, enums, refs }` após cada parse bem-sucedido, `selection_changed { kind, name } | null` a cada mudança de seleção, `status { tables, refs, zoom }` quando esses valores mudarem, `diagnostics` após cada parse, e `apply_patch`/`save_layout` para edições.

#### Scenario: Outline alimenta as views
- **WHEN** o parse do documento termina sem erro fatal
- **THEN** o host recebe `outline` e atualiza as views Schema e Relationships

#### Scenario: Patches serializados
- **WHEN** duas edições chegam em sequência rápida
- **THEN** o host aplica os `apply_patch` na ordem de chegada, pela fila serializada, sem perder nenhuma

### Requirement: Properties via host (fase 2)
Na fase 2, a seleção SHALL trafegar diagrama → host → Properties, e as edições da Properties SHALL voltar ao host como `apply_patch` do documento ativo. A Properties SHALL NOT falar diretamente com o webview do diagrama.

#### Scenario: Seleção chega à Properties
- **WHEN** o usuário seleciona `orders` no diagrama
- **THEN** a view Properties recebe a seleção pelo host e mostra os campos de `orders`
