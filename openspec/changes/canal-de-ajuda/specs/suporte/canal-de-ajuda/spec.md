# Spec

## Purpose
Dar ao usuário um caminho claro, a partir do app e da documentação, para pedir ajuda, relatar problemas e sugerir melhorias.

## ADDED Requirements

### Requirement: Modelos de issue
O repositório SHALL oferecer modelos para relatar problema e sugerir melhoria, e SHALL direcionar dúvidas para Discussions e falhas de segurança para o `SECURITY.md`.

#### Scenario: Usuário abre uma issue nova
- **WHEN** o usuário clica em "New issue" no repositório
- **THEN** vê as opções "Relatar problema", "Sugerir melhoria", "Tirar dúvida (Discussions)" e "Falha de segurança"

#### Scenario: Relato de problema
- **WHEN** o usuário escolhe "Relatar problema"
- **THEN** o formulário pede versão, sistema, modalidade (Desktop, Web, VS Code), passos, resultado esperado e obtido

### Requirement: Reportar problema a partir do app
O sistema SHALL oferecer a ação "Reportar problema" na paleta de comandos do Desktop, da Web e do VS Code, abrindo a página de nova issue com versão, sistema e modalidade preenchidos.

#### Scenario: Ação na paleta
- **WHEN** o usuário escolhe "Reportar problema" na paleta
- **THEN** o navegador abre o formulário de problema com a versão, o sistema e a modalidade já preenchidos

### Requirement: Nada do schema sai sem o usuário
A ação "Reportar problema" MUST NOT incluir o conteúdo do `.dbml`, do sidecar nem nomes de arquivos no link gerado.

#### Scenario: Link gerado
- **WHEN** o usuário aciona "Reportar problema" com um schema aberto
- **THEN** o link aberto contém só versão, sistema e modalidade

