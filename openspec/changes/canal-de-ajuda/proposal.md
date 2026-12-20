# Proposta

> Issue: #311

## Por quê

O app não coleta telemetria (`SECURITY.md`), então o único retorno dos usuários é o que eles escrevem. Hoje o repositório não tem modelos de issue nem Discussions, e o app não tem uma ação que leve até lá. A extensão só cita "GitHub Issues" no README do Marketplace.

## O que muda

- Modelos de issue no repositório: relatar problema (versão, sistema, modalidade, passos, esperado e obtido) e sugerir melhoria, com `config.yml` que aponta dúvidas para Discussions e falhas de segurança para o `SECURITY.md`.
- GitHub Discussions ligado, com categorias de dúvidas, ideias e anúncios.
- Ação "Reportar problema" na paleta de comandos do Desktop, da Web e do VS Code, que abre a página de nova issue com versão, sistema e modalidade já preenchidos, sem enviar nenhum schema.
- README, landing (FAQ e rodapé) e a página Problemas conhecidos levam para esses canais.

## Capabilities

### Capabilities novas
- `suporte/canal-de-ajuda`: por onde o usuário pede ajuda, relata problemas e sugere melhorias.

### Capabilities modificadas
- (nenhuma)

## Fora de escopo

- Telemetria ou envio automático de erros (o produto continua sem telemetria).
- Suporte por e-mail ou chat.

## Impacto

- `.github/ISSUE_TEMPLATE/` (novo), configuração do repositório (Discussions).
- Ação nova nas três modalidades: `crates/app` (paleta e `i18n/catalog.rs`), `packages/canvas-web` (paleta e `i18n.ts`), `vscode-extension` (comando e `package.nls*.json`); `gerado/acoes.json` da landing.
- `README.md`, `vscode-extension/README.md` e, na landing, FAQ, rodapé e `ajuda/problemas-conhecidos.mdx`.

