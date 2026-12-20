# Spec

## Purpose
Garantir que quem chega ao repositório no GitHub entenda o produto em uma linha e ache site, demo, download e documentação.

## ADDED Requirements

### Requirement: Descrição, site e tópicos
A página de dbmodeling/dbml SHALL mostrar uma descrição de uma frase, o link do site e os tópicos de busca do produto.

#### Scenario: Visitante abre o repositório
- **WHEN** alguém abre https://github.com/dbmodeling/dbml
- **THEN** o quadro "About" mostra a descrição, o link do site e os tópicos

#### Scenario: Busca por tópico
- **WHEN** alguém busca repositórios com o tópico `dbml` no GitHub
- **THEN** dbmodeling/dbml aparece no resultado

### Requirement: Prévia ao compartilhar
O repositório SHALL ter uma imagem de prévia social com o canvas atual.

#### Scenario: Link colado num chat
- **WHEN** alguém cola o link do repositório num chat ou rede social
- **THEN** a prévia mostra a imagem do canvas e o nome DB Modeling

### Requirement: Links no topo do README
O README SHALL ter, logo abaixo do título, links para site, demo, download e documentação.

#### Scenario: Visitante procura o download
- **WHEN** alguém abre o README
- **THEN** vê os quatro links antes de rolar a página

