## Purpose
Permitir instalar e atualizar o app DB Modeling e a CLI `dbml` pelo Homebrew.

## ADDED Requirements

### Requirement: Instalar o app pelo Homebrew
O sistema SHALL permitir instalar o app em Mac Apple Silicon com `brew install --cask dbmodeling/tap/db-modeling`.

#### Scenario: Instalação do app
- **WHEN** o usuário roda `brew install --cask dbmodeling/tap/db-modeling` num Mac Apple Silicon
- **THEN** o DB Modeling aparece em Applications na versão da última release estável

#### Scenario: Mac Intel
- **WHEN** o usuário roda o mesmo comando num Mac Intel
- **THEN** o Homebrew recusa com mensagem de que o app é só para Apple Silicon

### Requirement: Instalar a CLI pelo Homebrew
O sistema SHALL permitir instalar a CLI com `brew install dbmodeling/tap/dbml` em macOS e Linux.

#### Scenario: Instalação da CLI
- **WHEN** o usuário roda `brew install dbmodeling/tap/dbml`
- **THEN** `dbml --version` mostra a versão da última release estável

### Requirement: Tap acompanha a release
O tap SHALL ser atualizado com versão e SHA-256 novos a cada release estável, e MUST NOT mudar em pré-release.

#### Scenario: Nova release estável
- **WHEN** a release estável é publicada
- **THEN** `brew upgrade` instala a versão nova do app e da CLI
