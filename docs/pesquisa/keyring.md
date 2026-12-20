# Pesquisa: crate `keyring` e cofres de segredo por plataforma

Data: 2026-12-15. Referência: `openspec/changes/conexoes-salvas/` (D4, D6, D11, tickets `03` e `18`).

## 1. Versões atuais e arquitetura do `keyring`

No `crates.io`, o ecossistema `keyring` tem duas gerações ativas:

| Geração | Versão mais recente | Estrutura | Features / Seleção de backend |
|---|---|---|---|
| **3.x** | `3.6.3` | Crate monolítico (`keyring`) com os backends dentro do próprio pacote | Sem `default` features. Features explícitas por SO: `windows-native`, `apple-native`, `sync-secret-service` (+ `crypto-rust` ou `crypto-openssl`), `async-secret-service`, `linux-native` (`keyutils`). |
| **4.x** | `4.2.0` | Wrapper sobre `keyring-core = "1.1.0"` + crates separados por store (`windows-native-keyring-store = "1.1.0"`, `apple-native-keyring-store = "1.0.3"`, `dbus-secret-service-keyring-store = "1.1.0"`, `zbus-secret-service-keyring-store = "1.0.1"`) | `default = ["v1"]`. O feature `v1` ativa `zbus-secret-service-keyring-store` no Unix, `apple-native-keyring-store/keychain` no macOS/iOS e `windows-native-keyring-store` no Windows. Não expõe feature por SO para escolher `dbus-secret-service` dentro de `keyring` (o README da 4.x orienta linkar `keyring-core` + `*-keyring-store` diretamente caso queira escolher o store). |

### Risco crítico: fallback silencioso para `mock`

Confirmado no código-fonte de `keyring 3.6.3` (`src/lib.rs`, linhas 255–310): **não há feature habilitada por padrão** e, se nenhuma feature de backend aplicável ao SO alvo estiver ativa (por exemplo, `keyring = "3.6.3"` sem `features`), o crate compila silenciosamente:

```rust
pub use mock as default;
```

O `MockCredential` guarda o segredo apenas na memória da própria struct `Entry` (`CredentialPersistence::EntryOnly`) e perde tudo ao descartar a `Entry` ou encerrar o processo.

**Decisão aplicada neste repositório:**
- Fixar `keyring = { version = "=3.6.3", default-features = false }` e `dbus = "=0.9.12"` no `Cargo.toml` do workspace.
- Habilitar o backend explícito por `cfg(target_os)` em `crates/db-introspect/Cargo.toml` sob a feature opcional `keychain` (fora de `default`, mantendo `dbml-wasm` livre de dependências de sistema):
  - Linux / FreeBSD / OpenBSD: `["sync-secret-service", "crypto-rust"]`
  - macOS: `["apple-native"]`
  - Windows: `["windows-native"]`
- Travar em tempo de compilação com `compile_error!` se a feature `keychain` for ativada em um alvo sem backend nativo suportado.
- Manter um teste automatizado (`active_keyring_backend_is_not_mock`) que falha caso `default_credential_builder().persistence()` seja `CredentialPersistence::EntryOnly` ou o `Entry` resolva para `MockCredential` (ticket `18`).

---

## 2. Linux: Secret Service vs `keyutils` e `sync-secret-service` vs `zbus`

### Por que **não** usar `linux-native` (`keyutils`)

`linux-native` grava no keyring do kernel Linux (`keyutils`, sessão/usuário em RAM). **Não persiste após reiniciar a máquina**, e os modos híbridos (`linux-native-sync-persistent` / `linux-native-async-persistent`) exigem processo ativo para reidratar o cache do Secret Service após reboot. Por isso o projeto usa **exclusivamente** Secret Service no Linux.

### `sync-secret-service` (`dbus-secret-service`) vs `zbus` (`async-secret-service` / `zbus-secret-service`)

Inspeção do `Cargo.lock` do workspace:
- `dbus = 0.9.12` (via `libdbus-sys = 0.2.7`) já estava presente no lock por causa de `opener = 0.7.2` em `crates/cli`.
- `zbus = 5.19.0` já estava presente no lock por causa de `gpui-pre-linux` / `oo7` / `ashpd` / `notify-rust` em `crates/app`.

Comparação prática para `db-introspect` (compartilhado por `app` e `cli`):

| Critério | `sync-secret-service` (`keyring 3.6.3` → `dbus-secret-service 4.2.1`) | `async-secret-service` (`secret-service` + `zbus`) |
|---|---|---|
| Modelo de execução | **Puramente síncrono** (chamadas bloqueantes sobre `libdbus-1`), despachado fora do loop em `spawn_blocking` (CLI) e `background_executor` (GPUI) | Assíncrono sobre `zbus` (exige runtime `tokio` ou `async-io`). O próprio `keyring` (`hwchen/keyring-rs#132`) documenta deadlocks com `tokio` se chamado na thread principal |
| Criptografia de transporte D-Bus | `crypto-rust` (`aes`, `cbc`, `sha2`, `hkdf`, `block-padding` — todos já presentes no `Cargo.lock`, sem depender de `openssl`) | `crypto-rust` ou `crypto-openssl` |
| Dependência nativa no Linux | Linka dinamicamente `libdbus-1.so.3` via `pkg-config` (`libdbus-1-dev` no build; `libdbus-1-3` no `.deb`, `dbus-libs` no `.rpm`), salvo se `vendored` for ligado | Nenhuma lib C de D-Bus (fala o protocolo direto via socket Unix) |
| Risco de runtime duplo no `axum` | Nenhum | Pode puxar `async-io` ou conflitar com o runtime `tokio` do `dbml-cli` se mal configurado |

**Escolha:** `sync-secret-service` + `crypto-rust` (resolve no lock para `dbus-secret-service = 4.2.1` + `dbus = 0.9.12` + `zeroize = 1.9.1`). Como `crates/cli` já depende de `opener` → `dbus`, `libdbus-1` já integra o grafo do `dbml`; no empacotamento Linux, garantir `libdbus-1-3` no `Depends` do `.deb` e `dbus-libs` no `Requires` do `.rpm` (e em imagens Docker que precisem do binário dinâmico).

---

## 3. Detecção de indisponibilidade e listagem de entradas

### Como detectar indisponibilidade (`KeyringStore::available()`)

O `keyring` 3.6.3 não oferece um método dedicado de "healthcheck" do cofre. A detecção é feita sondando uma entrada sentinela fixa (`service = "dbmodeling"`, `account = "__probe__"`):

1. Verifica que o builder ativo não é `CredentialPersistence::EntryOnly` (mock).
2. Chama `Entry::new(KEYRING_SERVICE, KEYRING_PROBE_ACCOUNT)` e `entry.get_password()`:
   - `Ok(_)` ou `Err(Error::NoEntry)` → o daemon/cofre respondeu normalmente → **`available() == true`**.
   - `Err(Error::NoStorageAccess(_))` (cofre trancado e desbloqueio negado/cancelado) ou `Err(Error::PlatformFailure(_))` (sem D-Bus de sessão, sem daemon Secret Service, etc.) → **`available() == false`**.
3. O resultado fica em cache por sessão (`OnceLock<bool>`). Importante (risco C9 do `threat-model.md`): se o usuário destravar o cofre depois da primeira sondagem (ou travar durante a sessão), `get`/`set`/`delete` ainda tratam e propagam o erro real do backend em vez de assumir que o cache garante sucesso.

### Listagem de entradas

**Não há API para listar entradas** no `keyring` 3.6.3 (`Entry` expõe apenas `get_password`/`get_secret`, `set_password`/`set_secret`, `delete_credential` e `get_attributes`/`update_attributes`).
Portanto, o inventário de IDs (`ConnectionId`) permanece exclusivamente no `connections.json` (sem senhas), e o `KeyringStore` acessa cada segredo diretamente pelo par `(service = "dbmodeling", account = id)`.

---

## 4. Matriz de plataformas (D11)

### Windows 10 / 11 — Credential Manager (`windows-native`)

- Mapeia cada entrada como *Generic Credential* com `TargetName = "{id}.dbmodeling"`, `UserName = id` e persistência `CRED_PERSIST_ENTERPRISE`.
- A senha é convertida para **UTF-16 little-endian** (`CredWriteW`).
- **Limite do blob:** `CRED_MAX_CREDENTIAL_BLOB_SIZE = 2560` bytes (~1280 code units UTF-16; emojis/caracteres fora do BMP consomem 4 bytes cada). O `KeyringStore::set` (e `validate_secret_size`) valida esse teto de **2560 bytes UTF-16** antes de chamar o backend em todas as plataformas, evitando incompatibilidade entre sistemas operacionais.
- **Compartilhamento App ↔ CLI:** ambos rodam sob o mesmo usuário Windows e compartilham o Credential Manager sem prompt adicional.
- **Concorrência:** a documentação do módulo `windows.rs` no `keyring` alerta que leituras/escritas simultâneas à mesma entrada em threads distintas não têm ordenação garantida pelo Windows.

### Linux (Ubuntu 22.04/24.04 e Fedora 40/41) — Secret Service (`sync-secret-service`)

- **GNOME Keyring** (padrão no Ubuntu Desktop e Fedora Workstation): implementa `org.freedesktop.secrets`. Quando o cofre de login está trancado (ex.: login automático), a primeira leitura/escrita dispara o prompt de desbloqueio; cancelar resulta em `NoStorageAccess`.
- **KDE / KWallet** (Kubuntu e Fedora KDE Spin): usa o wrapper Secret Service do KWallet (`kwalletd5`/`kwalletd6`/`ksecretd`). O `keyring` grava senhas com content type `text/plain` (`set_password` no `dbus-secret-service 4.2.1` usa `text/plain` para texto), compatível com a exigência do KWallet de UTF-8 para entradas de senha. Se a carteira KDE estiver fechada ou o suporte Secret Service desativado, retorna erro de acesso/plataforma.
- **Sessão SSH / headless / Docker / WSL:** sem `DBUS_SESSION_BUS_ADDRESS` ou sem daemon Secret Service rodando, `SecretService::connect` retorna `PlatformFailure` → `available()` devolve `false`. A UI desabilita "Salvar senha" com aviso explícito e **nunca** grava em texto puro. Em WSL, não há coleção `default` configurada por padrão.
- **Verificação manual sem Secret Service:** em uma sessão sem barramento (ex.: `DBUS_SESSION_BUS_ADDRESS=""`), confirmar que `KeyringStore::new().available()` retorna `false` e `set`/`get` retornam `SecretStoreError::Unavailable` sem fallback em arquivo.

### macOS (Apple Silicon & Intel) — Keychain de login (`apple-native`)

- Usa `security-framework` (`SecKeychain` padrão de login) com atributos `service = "dbmodeling"` e `account = id` (nenhum dos dois pode ser vazio, pois a API do macOS trata string vazia como curinga; `validate_id` já bloqueia `id` vazio).
- **ACL entre Desktop e CLI (`dbml`):** na API clássica do Keychain (`SecKeychain`), cada item recebe uma ACL vinculada à identidade do binário que o criou. Como o app Desktop e o binário `dbml` têm identidades diferentes, quando o `dbml` acessa uma senha gravada pelo app (ou vice-versa), o macOS exibe o diálogo de permissão (*"dbml deseja usar suas informações confidenciais armazenadas em 'dbmodeling'..."* — Permitir / Permitir sempre / Negar).
- **Builds sem assinatura Developer ID estável (ad-hoc):** quando a identidade/CDHash muda a cada build ou atualização sem um Designated Requirement estável de Developer ID, o Keychain trata a nova versão como outro aplicativo e volta a exibir o prompt de acesso.
- **Relação com o bug do auto-update (ticket `11`):** no fluxo atual de atualização no macOS (`crates/app/src/install_macos/mod.rs`, `crates/updater/src/policy/mod.rs`), há falha em que o sistema não exibe o prompt de senha esperado e o app fecha (crash). Esse bug precisa estar corrigido antes do lançamento de conexões salvas, garantindo que nenhum caminho de erro no update derrube o app e que prompts de autorização/Keychain após atualização funcionem de forma segura.

---

## 5. Verificação de supply chain (ticket `18`)

- `keyring = "=3.6.3"`, `dbus = "=0.9.12"` e `zeroize = "=1.9.1"` fixados no `Cargo.toml` do workspace; `dbus-secret-service = 4.2.1` travado no `Cargo.lock`.
- CLI avulsa musl estática (#310): em `target_env = "musl"` o `db-introspect` liga `dbus` com a feature `vendored`, que compila o libdbus junto (via `musl-gcc`) em vez de ligar `libdbus-1.so`; os pacotes glibc seguem com o libdbus do sistema.
- `deny.toml` verifica advisories/yanked (`yanked = "deny"`), licenças (`MIT OR Apache-2.0` de `keyring`, `dbus-secret-service`, `dbus` e `zeroize` estão na allowlist), e fontes (`crates.io` oficial apenas).
- `.github/workflows/security.yml` já executa `cargo audit` e `cargo deny --locked check` em PRs/pushes que alteram `Cargo.toml`, `Cargo.lock`, `deny.toml` ou `crates/**/Cargo.toml`.
