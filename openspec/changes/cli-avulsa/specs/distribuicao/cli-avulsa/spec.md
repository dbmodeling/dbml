# Spec Delta (`specs/distribuicao/cli-avulsa/spec.md`)

## Purpose
Permitir usar a CLI `dbml` (servidor local, import, export, agente do VS Code) sem instalar o app Desktop.

## ADDED Requirements

### Requirement: Binários avulsos em cada release estável
O sistema SHALL anexar a cada release estável a CLI `dbml` para Linux x64, Linux arm64, macOS arm64, macOS x64 e Windows x64, cada uma com o arquivo `.sha256` correspondente.

#### Scenario: Download no Linux sem o app
- **WHEN** o usuário baixa o arquivo da CLI para Linux x64 da release e roda `./dbml --version`
- **THEN** a versão impressa é a da release, sem instalar o app nem bibliotecas extras

#### Scenario: Conferir o download
- **WHEN** o usuário roda `sha256sum -c` com o `.sha256` do arquivo
- **THEN** a conferência passa

### Requirement: Extensão orienta quando falta a CLI
A extensão do VS Code SHALL mostrar, quando não encontrar o `dbml`, uma mensagem com o link para baixar a CLI avulsa.

#### Scenario: Extensão instalada só pelo Marketplace
- **WHEN** o usuário abre o agente ou a conexão com banco sem ter o `dbml` no PATH
- **THEN** aparece uma mensagem que explica que falta a CLI e oferece o link de download

### Requirement: Documentação indica a CLI avulsa
README, notas da release e guias de instalação SHALL indicar a CLI avulsa para quem instalou o app pela Microsoft Store ou só a extensão.

#### Scenario: Usuário da Store
- **WHEN** o usuário lê a seção da Microsoft Store no guia de Windows
- **THEN** encontra que a cópia da Store não traz a CLI e o link para a CLI avulsa
