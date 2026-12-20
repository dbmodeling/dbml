# Spec Delta

## Purpose
Definir o canal oficial de distribuição da extensão DB Modeling para VS Code e o que a release publica.

## ADDED Requirements

### Requirement: Marketplace como único canal
O sistema SHALL publicar a extensão apenas no VS Code Marketplace, com o identificador `dbmodeling.dbmodeling-vscode`, a cada tag estável.

#### Scenario: Tag estável
- **WHEN** uma tag estável é publicada
- **THEN** a extensão da mesma versão aparece no Marketplace e nenhum outro registro de extensões é usado

#### Scenario: Pré-release
- **WHEN** a tag é pré-release
- **THEN** a extensão não é publicada no Marketplace

### Requirement: Release sem o build da extensão
A página da Release no GitHub MUST NOT anexar o arquivo `.vsix` da extensão.

#### Scenario: Anexos da release
- **WHEN** a release de uma tag é publicada
- **THEN** a lista de anexos não tem nenhum arquivo `.vsix` e o `SHA256SUMS.txt` não o cita

### Requirement: Documentação aponta só para o Marketplace
README, notas da release e documentação da landing SHALL indicar o Marketplace como a forma de instalar a extensão e SHALL NOT citar Open VSX nem download do `.vsix`.

#### Scenario: Usuário procura como instalar
- **WHEN** o usuário lê o README, as notas da release ou o guia de instalação do VS Code
- **THEN** encontra só o link do Marketplace (e o comando `code --install-extension dbmodeling.dbmodeling-vscode`)
