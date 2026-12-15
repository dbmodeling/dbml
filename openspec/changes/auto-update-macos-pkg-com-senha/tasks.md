# Tarefas

Pré-requisito: arquivar `corrigir-auto-update-macos-pkg` (ou concluir 3.2, 3.3 e 4.x dela) antes de arquivar esta. A capability `auto-update/elegibilidade` nasce lá e esta change a modifica. A tarefa manual 4.2(a) dela roda num build **sem** esta change.

## 1. Pacote e release (D2, D3)

- [x] 1.1 `scripts/build-macos.sh`: component plist via `pkgbuild --analyze`, com `BundleIsRelocatable=false`, `BundleIsVersionChecked=true` e `BundleOverwriteAction=upgrade`, passado em `--component-plist`.
- [x] 1.2 CI (`release.yml`, job do macOS): `pkgutil --expand` do `.pkg` e falha se o `PackageInfo` tiver `<relocate>` com conteúdo.
- [x] 1.3 Publicar o alias `db-modeling-macos-arm64.pkg` (além de `db-modeling-macos-setup.pkg`).
- [x] 1.4 `PLATFORM_MACOS_AARCH64_PKG` em `updater/src/constants.rs`, variante `PlatformKey::MacosAarch64Pkg` + `as_str` (`platform.rs`); testes do manifesto com a chave nova e com um manifesto antigo sem ela (`MissingPlatform`).
- [x] 1.5 `generate-update-manifest.sh` (exigir o `.pkg`; `team_id` só em build assinado) e `verify-update-manifest.sh`; `scripts/tests/update_manifest_test.sh`.

## 2. Política (D1)

- [x] 2.1 Testes vermelhos em `policy/tests.rs`:
  - root + `/Applications` + `pkgutil --file-info` com `com.dbmodeling.app` ⇒ `Package`;
  - o mesmo com `/Applications` sem escrita (usuário padrão) ⇒ `Package`;
  - root fora de `/Applications` ⇒ `SystemManaged`;
  - recibo esquecido ⇒ `SystemManaged`;
  - recibo órfão com bundle do usuário ⇒ `Bundle`;
  - translocation continua antes.
- [x] 2.2 `PolicyEnv::macos_pkg_owns` (fake + `SystemEnv` via `pkgutil --file-info`, caminho canônico), guardado após a primeira leitura; `install_kind()` público como fonte única.

## 3. Estado e worker (D5)

- [x] 3.1 `crates/updater/src/state.rs`:
  - estado `ReadyToInstall(version)`, com `confirm_install`, `cancel_install` e a regra com `begin_check` e `pending`;
  - testes: cancelar não apaga `pending`; versão maior substitui; `is_busy` falso.
- [x] 3.2 `InstallError::Cancelled` e `Installer::requires_confirmation()` (padrão `false`) em `update_install.rs`; override de `Installer::platform()` e checagem `WrongPlatform` no macOS, como no Linux.
- [x] 3.3 Worker:
  - ao entrar em `ReadyToInstall`, soltar o `VerifiedUpdate` e liberar a `UpdateLock`;
  - no clique, retravar e reconstruir a partir do cache com `recheck`;
  - teste: a rodada automática nunca chama o instalador elevado.
- [x] 3.4 `Drop` do controller encerra o filho `osascript`; teste com `Host` falso.

## 4. Instalador elevado (D2, D4)

- [x] 4.1 `install_macos/`: ramo `Package` consumindo `install_kind()`, sem nova detecção; o ramo `Bundle` (`rsync`) não muda.
- [x] 4.2 Fonte AppleScript e script shell como constantes; argumentos só por `argv`; `env -i`, `PATH` fixo, caminhos absolutos, `set -eu`, `trap`. Testes das linhas de comando com caminho contendo espaço, `'`, `"`, `$` e `` ` ``.
- [x] 4.3 Protocolo de saída: `0`, `-128` ⇒ `Cancelled`, `10`/`11`/`12` e demais ⇒ `Failed`; parse com testes.
- [x] 4.4 Conferência pós-instalação: `Info.plist`, `pkgutil --pkg-info` e, com `team_id`, `codesign --verify` + Team ID; teste "installer 0, mas versão velha ⇒ `Failed`".
- [x] 4.5 Fallback: oferecer abrir o `.pkg` no Installer.app (`open -a Installer`) quando a elevação falhar.

## 5. UI e i18n

- [x] 5.1 `updater_ui.rs` + `i18n/catalog.rs` (pt-BR/en-US): "Pronta: instalar (pede a senha)", "Aguardando a senha", "Atualização cancelada", "O instalador terminou, mas a versão não mudou", texto do prompt com a versão e o novo `KEY_SYSTEM_MANAGED`.
- [x] 5.2 Comando `update.install_ready` na command palette (constante `ACTION_*`), acessível pelo teclado; teste de registro da ação.
- [x] 5.3 Limpeza do cache na inicialização quando nenhuma rodada vai rodar (D6): `try_lock` + `sweep_orphans`, com testes.

## 6. Scripts (D7, D8)

- [x] 6.1 `build-macos.sh`: `sign_app_bundle` com `-s -` sem identidade (binários, depois o bundle, sem `--deep`); avaliar `--options runtime`; `codesign --verify --deep --strict` no fim.
- [x] 6.2 `install.sh`: `sysctl -n hw.optional.arm64` no Darwin; teste em `scripts/tests/install_test.sh` (Intel aborta sem baixar; arm64 segue).
- [x] 6.3 Teste com stderr real do openrsync (A6) em `install_macos/tests.rs`.

## 7. Verificação manual num Mac (A7, A8)

- [ ] 7.1 Instalar pelo `install.sh` (com esta change), publicar uma release de teste maior e confirmar:
  - o aviso "pronta" aparece;
  - o diálogo de senha abre e o `installer` conclui;
  - a conferência passa e o app reabre na versão nova;
  - o bundle continua do `root` e `pkgutil --pkg-info` mostra a versão nova.
- [ ] 7.2 Com uma cópia do app em `~/Downloads`: a atualização só muda `/Applications`.
- [ ] 7.3 Cancelar a senha: "cancelada", o estado volta a pronta e o diálogo não reaparece sozinho.
- [ ] 7.4 Trocar o `.pkg` no cache **com o diálogo de senha aberto**: a conferência falha sem instalar.
- [ ] 7.5 Abrir o app pelo terminal com `PATH`/`PERL5OPT` alterados: o shell elevado não os usa (`env` registrado no log de teste).
- [ ] 7.6 Usuário padrão (sem admin): o diálogo pede um admin e a atualização conclui.
- [ ] 7.7 Instalação pelo `.dmg` (bundle do usuário): atualização pelo `rsync` sem prompt do TCC (A8); registrar.
- [ ] 7.8 Cache sem versões antigas depois de abrir o app com a atualização desativada.

## 8. Docs e fechamento

- [x] 8.1 `docs/auto-update.md`: tabela de tipos do macOS, fluxo elevado, protocolo de saída, A3/A4/A8/A9/A10 como limites conhecidos e o checklist do item 7.
- [x] 8.2 ADR: D1, D2 e o limite de segurança sem Developer ID (criar `openspec/adr/0010-auto-update-desktop.md` se a change anterior não criar).
- [x] 8.3 Notas da release: uma atualização manual para sair da 0.9.0 (ver "Plano de migração").
- [x] 8.4 `cargo test --workspace`, `cargo clippy -p app -p updater -p updater-net --all-targets -- -D warnings` e os testes de `scripts/tests/`.
