# Design

## Auditoria do macOS (15/12/2026)

Máquina: macOS 27.0.1 (26A434), Apple Silicon, DB Modeling 0.9.0 instalado pelo `scripts/install.sh`. Revisão sênior Rust/macOS feita sobre a primeira versão deste design; os achados dela estão incorporados (B1–B4, I1–I8).

| # | Achado | Evidência | Gravidade | Nesta change |
|---|---|---|---|---|
| A1 | Instalação pelo `.pkg` (inclusive pelo `install.sh`) nunca se atualiza | `install.sh:391` (`sudo installer -pkg`); bundle e conteúdo `root:wheel`; `pkgutil --pkg-info com.dbmodeling.app` = 0.9.0; política ⇒ `SystemManaged` | Alta | D1, D2 |
| A2 | Assimetria: Linux (`pkexec`) e Windows (UAC) atualizam a instalação de sistema pedindo senha; o Mac desliga | `install_linux/mod.rs` (`install_package`); `auto-update-helper` | Alta | D1 |
| A3 | Release sem assinatura: só o binário tem a assinatura ad-hoc do linker, sem selo do bundle | `codesign -dv`: `flags=0x20002(adhoc,linker-signed)`; `spctl`: "code has no resources but signature indicates they must be present" | Média | D7 |
| A4 | Mac Intel: sem build nem atualização, e o `install.sh` instala o `.pkg` arm64 num Intel | `MacosInstaller::is_supported` = `aarch64`; o ramo Darwin do `install.sh` não olha a CPU | Média | D8 (só a parada) |
| A5 | Cache cresce sem limite quando nenhuma rodada roda | `~/Library/Caches/db-modeling/updates/{0.5.0,0.6.0,0.7.0}` = 64 MB; `sweep_orphans` só roda dentro de uma rodada (`round.rs:280`) | Baixa | D6 |
| A6 | `/usr/bin/rsync` é o **openrsync** (protocolo 29) | flags e mensagens compatíveis com `RSYNC_PERMISSION_PATTERNS` | Info | teste com stderr real |
| A7 | Instalador do Mac nunca verificado ponta a ponta | "NÃO VERIFICADO no macOS"; tarefa 4.2 da change anterior aberta | Média | tarefa 7 |
| A8 | TCC "App Management" com app ad-hoc reescrevendo o próprio bundle (caminho do `.dmg`) | Hipótese; não afeta o caminho do `.pkg` (quem escreve é o PackageKit) | ? | tarefa 7 |
| A9 | Logs no Mac ficam em `~/.config/db-modeling/logs/` | `ls` | Baixa | fora |
| A10 | Identidade ad-hoc = cdhash, que muda a cada build: Keychain (Conexões Salvas, `keyring` `apple-native`) e TCC pedem permissão de novo a cada versão | `crates/db-introspect/Cargo.toml:48`; comportamento do macOS (suposição) | Média | fora (registrado); resolve com Developer ID |
| A11 | `.pkg` relocável no CI: antes do macOS 27, `pkgbuild` marca o bundle como relocável por padrão, e o `installer` atualiza qualquer cópia achada pelo `CFBundleIdentifier` | `man pkgbuild` (macOS 27): "defaults to false" só a partir do 27; `build-macos.sh:302-307` sem `--component-plist`; runner `macos-latest` < 27 | Alta | D3 |
| A12 | `BundleIsVersionChecked=true`: o `installer` pode pular o bundle e sair com 0 | `pkgbuild --analyze` | Alta | D4 |

## Decisões

### D1. Tipo de instalação no macOS, com uma fonte só

A política (`crates/updater`) passa a **classificar** a instalação e o instalador do app consome essa classificação, sem detectar de novo:

| Condição (nesta ordem, depois de translocation e pasta indeterminada) | Tipo |
|---|---|
| `canonicalize(bundle) == /Applications/DB Modeling.app` **e** `pkgutil --file-info <bundle>` traz `pkgid: com.dbmodeling.app` com `uid: 0` | `Package` (elegível) |
| bundle do usuário, árvore atualizável (sonda atual) | `Bundle` (`.dmg` + `rsync`) |
| bundle de outro dono, sem a condição acima | `SystemManaged` |
| bundle do usuário sem escrita | `NotWritable` |

- O teste de `Package` vem **antes** da sonda de escrita em `/Applications` (I1): um usuário padrão não escreve em `/Applications` (`root:admin 775`), e mesmo assim pode atualizar pedindo a senha de um admin.
- Recibo órfão (app apagado, ou `.dmg` arrastado por cima): o dono vira o usuário ⇒ `Bundle`. Recibo esquecido (`pkgutil --forget`) ⇒ `SystemManaged`. Uma cópia do root fora de `/Applications` ⇒ `SystemManaged` (o `installer` escreveria em outro lugar).
- `PolicyEnv` ganha `macos_pkg_owns(&Path) -> bool`. A resposta fica guardada após a primeira leitura. A API pública expõe `install_kind()` para `install_macos` usar.
- *Alternativa:* `install.sh` pelo `.dmg`, sem sudo. Fica como opção se a elevação se mostrar ruim de usar.
- *Alternativa:* `chown` no `postinstall`. Continua rejeitada (D3 da change anterior).

### D2. Instalação elevada do `.pkg`

**Manifesto.** A plataforma nova `macos-aarch64-pkg` aponta para `db-modeling-macos-arm64.pkg` (alias com arquitetura, como o `.dmg`). Clientes antigos ignoram a chave nova (`platforms` é um `HashMap`), e o minisign cobre o manifesto inteiro. `generate-update-manifest.sh` passa a exigir o `.pkg`.

**Comando.** O app roda `/usr/bin/osascript` com uma fonte AppleScript fixa (constante) e todos os dados em `argv`:

```applescript
on run argv
  try
    do shell script "/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/sh -c " & quoted form of item 1 of argv & " dbm " & quoted form of item 2 of argv & " " & quoted form of item 3 of argv & " " & quoted form of item 4 of argv with prompt (item 5 of argv) with administrator privileges without altering line endings
    return "0"
  on error m number n
    return (n as text)
  end try
end run
```

- `item 1` = script shell (constante); `2` = caminho do `.pkg` no cache; `3` = SHA-256 do manifesto; `4` = Team ID ou vazio; `5` = texto do prompt (i18n, com a versão).
- `env -i` e o `PATH` fixo cortam o ambiente herdado do app, que pode vir do Terminal (I3/B3): `PATH` com `~/.local/bin`, `PERL5OPT`/`PERL5LIB` (o `shasum` é Perl), `DYLD_*`.
- `quoted form` preservou `' " $( ) \`` no teste da revisão. O AppleScript não interpola nada.

**Script shell (item 1)**, com caminhos absolutos:

```sh
set -eu
d=$(/usr/bin/mktemp -d /private/var/tmp/dbm-update.XXXXXX)
trap '/bin/rm -rf "$d"' EXIT
/bin/cp "$1" "$d/u.pkg"
[ "$(/usr/bin/shasum -a 256 "$d/u.pkg" | /usr/bin/cut -d' ' -f1)" = "$2" ] || exit 10
if [ -n "$3" ]; then
  /usr/sbin/pkgutil --check-signature "$d/u.pkg" | /usr/bin/grep -q "($3)" || exit 11
fi
/usr/sbin/installer -pkg "$d/u.pkg" -target / || exit 12
```

- A cópia para a pasta `0700` do root **antes** da verificação fecha o TOCTOU. O `.pkg` flat é um xar só; o `installd` lê `$d/u.pkg`, que o usuário não pode alterar.
- `pkgutil --check-signature` só roda com Team ID: num pacote sem assinatura ele sai com 1.

**Protocolo de saída (I3).** O `osascript` sai com 0 e imprime um número em stdout:

| Saída | Resultado |
|---|---|
| `0` | conferir a versão (D4) |
| `-128` | `Cancelled` |
| `10` / `11` | `Failed` (SHA / Team ID divergente), com log |
| `12` | `Failed` (`installer`), com log |
| outro (`-600xx` de autorização, MDM etc.) | `Failed`, com log, sem repetir o pedido |
| `osascript` não executa | `Failed`; a UI oferece abrir o `.pkg` copiado no Installer.app (`open -a Installer`) |

- *Alternativa:* `AuthorizationExecuteWithPrivileges`. Rejeitada: obsoleta desde 10.7 e exige FFI.
- *Alternativa:* `SMAppService` com helper. Rejeitada por agora: exige Developer ID.
- **Limite conhecido (para o ADR):** sem Developer ID e hardened runtime, um malware do usuário pode mostrar um prompt idêntico ou injetar dylib no app e trocar o `argv`. Isso não piora o cenário atual, porque o mesmo malware já roda como o usuário.

### D3. Pacote não relocável (A11)

`build-macos.sh` gera um component plist com `pkgbuild --analyze` e fixa `BundleIsRelocatable=false`, `BundleIsVersionChecked=true` e `BundleOverwriteAction=upgrade`. Depois passa `--component-plist` ao `pkgbuild`. O CI expande o pacote (`pkgutil --expand`) e falha se o `PackageInfo` tiver `<relocate>` com conteúdo.

### D4. Conferência depois do `installer` (A12)

Com saída `0`, o app só considera instalado se:
1. `CFBundleShortVersionString` de `/Applications/DB Modeling.app/Contents/Info.plist` é a versão do manifesto;
2. `pkgutil --pkg-info com.dbmodeling.app` mostra essa versão;
3. em build assinado, `codesign --verify --deep --strict` e o Team ID do bundle instalado batem, como no caminho do `.dmg`.

Se alguma falhar, o resultado é `Failed` ("o instalador terminou, mas a versão não mudou"), sem "Reiniciar".

**App em execução.** O `upgrade` substitui o bundle de forma atômica. O processo velho continua com os inodes antigos, e o relaunch (`relaunch.rs`) executa o binário novo. A ordem é: instalar com o app aberto e sair só depois da conferência.

### D5. Estado "pronta para instalar" e senha só por ação do usuário (B4)

Hoje não existe estado "baixado, não instalado" (`updater/src/state.rs:3-5`), e `download_verified` leva direto a `Installing`. Esta change acrescenta:

- `Installer::requires_confirmation() -> bool`: `true` só para o tipo `Package` do macOS. Linux e Windows não mudam.
- Estado `ReadyToInstall(version)`:
  - não conta como ocupado para `begin_check`; uma checagem nova com a mesma versão mantém o estado e uma versão maior substitui;
  - não persiste após reiniciar o app: o arquivo continua no cache e a próxima rodada o reencontra (`recheck`) sem baixar de novo;
  - convive com `pending` (o "Reiniciar" de uma versão já instalada), sem apagá-lo.
- **Trava:** ao entrar em `ReadyToInstall`, o `VerifiedUpdate` é solto e a `UpdateLock` liberada. Ao clicar em instalar, o worker pega a trava de novo e reconstrói o `VerifiedUpdate` a partir do cache, com `recheck` do SHA. Nenhuma trava fica presa esperando o usuário.
- Transições: `confirm_install()` ⇒ `Installing`; `cancel_install()` (saída `-128`) ⇒ volta a `ReadyToInstall`, sem mexer em `pending`; `InstallError::Cancelled` é uma variante nova, que a UI mostra como "Atualização cancelada", não como "Falha".
- **Sem "instalar ao sair" no macOS (I5):** só por clique. Se o app fechar com o diálogo de senha aberto, o filho `osascript` é encerrado (`kill`) no `Drop` do controller, antes da cópia acontecer.
- **UI (regras do `CLAUDE.md`):**
  - botão "Instalar atualização (pede a senha)" no controle de atualização;
  - comando `update.install_ready` na command palette, acessível pelo teclado, sem modal próprio (o diálogo de senha é do sistema);
  - sem undo: é uma ação do sistema, fora do documento, como "Reiniciar".
- Diálogo ignorado: sem prazo. O estado fica `Installing` enquanto o `osascript` espera, e a UI mostra "aguardando a senha".

### D6. Limpar o cache quando nenhuma rodada vai rodar (A5)

Na inicialização do worker, se nenhuma rodada vai rodar (razão de desativação, `auto_update` desligado ou instalador não suportado, como no Intel), tenta pegar a `UpdateLock` sem esperar e chama `sweep_orphans`. A regra de idade (> 24 h) e a trava continuam.

### D7. Assinatura ad-hoc completa sem identidade (A3)

Sem `MACOS_CODESIGN_IDENTITY`, `sign_app_bundle` roda com `-s -`: assina `Contents/MacOS/*` e depois o bundle, sem `--deep`. Fica avaliado `--options runtime`, que bloqueia injeção de dylib no bundle do root, se não quebrar o GPUI. O fim é `codesign --verify --deep --strict`. Isso não muda o Gatekeeper para `.dmg`/`.pkg` baixados pelo navegador nem resolve A10.

### D8. `install.sh` no Mac Intel (A4)

O ramo Darwin usa `sysctl -n hw.optional.arm64` (e não `uname -m`, que dá `x86_64` num terminal sob Rosetta) e aborta antes do download se não for `1`.

## Riscos / Trade-offs

- [Diálogo de senha incomoda] → só aparece por clique (D5).
- [`osascript` bloqueado por MDM] → `Failed` com log e a opção de abrir o `.pkg` no Installer.app.
- [Cada atualização reaplica `root:wheel 755` em `/usr/local/bin`] → o `PackageInfo` tem `overwrite-permissions="true"`; é o modo padrão da pasta. Registrado.
- [Ordem com a change anterior] → a tarefa manual 4.2(a) dela espera `SystemManaged` no `.pkg`; precisa rodar num build sem esta change.

## Plano de migração

Quem tem a 0.9.0 (ou anterior) do `.pkg` precisa de **uma** atualização manual para receber este código: rodar o `install.sh` de novo, ou passar o bundle para o usuário (`sudo chown -R "$(whoami)":staff "/Applications/DB Modeling.app"`), que leva ao caminho `Bundle`. Depois disso, as versões seguintes chegam pelo app. As notas da release devem dizer isso.
