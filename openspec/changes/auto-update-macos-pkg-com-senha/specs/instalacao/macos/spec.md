# Spec Delta

## Purpose

Define o que o instalador por linha de comando garante ao instalar o app Desktop no macOS, incluindo as arquiteturas aceitas.

## ADDED Requirements

### Requirement: Arquitetura não suportada
O instalador SHALL recusar a instalação num Mac cuja CPU não tem build publicado, com uma mensagem que diga isso, e MUST NOT baixar nem instalar um app de outra arquitetura. A detecção MUST considerar a CPU real, não a do terminal emulado.

#### Scenario: Mac Intel
- **WHEN** o instalador roda num Mac com CPU Intel
- **THEN** ele para com a mensagem de arquitetura não suportada, sem download e sem instalar nada

#### Scenario: Apple Silicon
- **WHEN** o instalador roda num Mac Apple Silicon
- **THEN** ele instala normalmente

#### Scenario: Terminal sob Rosetta
- **WHEN** o instalador roda num Mac Apple Silicon a partir de um terminal emulado em x86_64
- **THEN** ele instala normalmente
