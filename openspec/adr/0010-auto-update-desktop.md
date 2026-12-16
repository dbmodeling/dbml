# ADR 0010: Auto-update do App Desktop

**Status:** aceita (2026-12-15)
**Changes:** `openspec/changes/corrigir-auto-update-macos-pkg/`, `openspec/changes/auto-update-macos-pkg-com-senha/`
**Detalhes:** `docs/auto-update.md`; pesquisa em `docs/pesquisa/auto-update-desktop.md`

## Contexto
O App Desktop precisa se atualizar sozinho em Windows, macOS e Linux sem servidor próprio. As releases ficam no GitHub. A CLI `dbml` vem no pacote do Desktop, e a extensão VS Code atualiza pelo Marketplace. Este registro junta as decisões que antes só estavam em `docs/auto-update.md` e nas changes do macOS.

## Decisão
- **Modelo do Zed.** O app consulta um manifesto `latest.json` assinado com minisign na release mais recente. Ele baixa o artefato da plataforma, confere o SHA-256 do manifesto e instala. Não há telemetria além da versão no `User-Agent`.
- **Política antes da rede.** `updater::policy` decide, sem acessar a rede, se a instalação pode ser atualizada e de que tipo ela é. Quando não pode, nada é baixado e a UI mostra a razão.
- **Exceção da sincronia.** Só o Desktop tem auto-update. A CLI acompanha o Desktop e a extensão usa o Marketplace.
- **Microsoft Store atualiza a cópia da Store.** O Windows tem dois canais: o `.exe` (Inno Setup), que se atualiza pelo modelo do Zed, e o MSIX da Microsoft Store. Com identidade de pacote (`GetCurrentPackageFullName`), a política devolve `StorePackage` e o app não se atualiza sozinho; a Store entrega a versão nova, que o CI envia ao Partner Center a cada tag estável.
- **Instalação de sistema pede senha, como em cada SO.** Windows usa UAC; Linux `.deb`/`.rpm` usa `pkexec`. No macOS, quando o app é a instalação do `.pkg` (`/Applications/DB Modeling.app`, do `root`, atribuído pelo `pkgutil` a `com.dbmodeling.app`), o app instala o `.pkg` novo com `osascript … with administrator privileges`, sob estas regras:
  - **Senha só por clique.** A senha só é pedida quando o usuário escolhe instalar uma atualização já baixada (estado `ReadyToInstall`). A rodada automática nunca pede senha.
  - **Comando elevado fixo e isolado.** O comando é uma constante com `env -i`, `PATH` fixo e caminhos absolutos, e recebe os dados só por `argv`.
  - **Conferência no root.** O SHA do manifesto (e o Team ID, em build assinado) é conferido numa cópia do `.pkg` em uma pasta do root, depois da senha.
  - **Pacote não relocável.** O `.pkg` é gerado não relocável, e a versão é conferida no disco depois do `installer`.
- **Bundle do usuário no macOS.** Instalado pelo `.dmg`, o app é atualizado com `hdiutil` + `rsync` sobre o próprio bundle, sem senha.
- **Rejeitado:**
  - `chown` do bundle no `postinstall` do `.pkg`: num Mac com vários usuários, um deles passaria a controlar o binário de todos;
  - `AuthorizationExecuteWithPrivileges`: obsoleta;
  - `SMAppService`: exige Developer ID.

## Consequências
- **Uma atualização manual na migração.** Quem tem uma versão sem este código, instalada pelo `.pkg`, precisa atualizar à mão uma vez.
- **Limite sem Developer ID.** Sem Developer ID e hardened runtime, um malware do usuário pode imitar o diálogo de senha ou injetar código no app. O risco não aumenta, porque esse malware já roda como o usuário. Fica como limite conhecido até haver assinatura real.
- **Plataforma nova no manifesto.** O manifesto ganhou `macos-aarch64-pkg`. Clientes antigos ignoram chaves desconhecidas, e o minisign cobre o manifesto inteiro.
