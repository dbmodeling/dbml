# CI rápido para workspace Rust grande no GitHub Actions

Pesquisa feita em 2026-12-20. Fontes primárias com link. Itens marcados como
**[não verificado em fonte]** vêm de conhecimento geral e devem ser conferidos antes de virar decisão.
Nenhum workflow foi editado.

## 1. Escopo do cache do GitHub Actions

Fonte: <https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching>

- Uma execução restaura caches da **própria branch** ou da **branch padrão**. Em PR, também da branch base.
- PR (`refs/pull/N/merge`): o cache salvo fica no escopo do merge ref. Só re-execuções do mesmo PR o restauram. Ele não serve a ninguém mais.
- Branches filhas e irmãs não se enxergam. **Tags são isoladas**: "cannot restore caches created for different tag names". Um cache salvo em `v1.2.3` não serve a `v1.2.4`.
- A branch padrão serve a todos (leitura). A tag, o PR e a branch feature restauram dela. Por isso o cache de release deve ser **salvo na `main`** (ou numa branch que seja a padrão), não na tag.
- Eventos de baixa confiança (`pull_request_target`, `issue_comment`, `workflow_run`) só leem os caches da padrão. `push` e `schedule` escrevem.
- Refs por evento (<https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows>):
  - `schedule`: `GITHUB_REF` é a branch padrão e o SHA é o último commit dela. Serve para "aquecer" o cache da padrão.
  - `workflow_dispatch`: ref da branch ou tag escolhida.
  - `merge_group`: ref próprio da fila (`gh-readonly-queue/...`), com escopo de cache próprio.
  - `pull_request`: `refs/pull/N/merge`.
- Limite: 10 GB por repositório por padrão. Remoção por LRU (do menos recentemente acessado) ao estourar. Entradas sem acesso há mais de 7 dias são removidas. Limite de taxa: 200 uploads e 1.500 downloads por minuto.
- **Mudou em 2025-11-20**: o limite pode passar de 10 GB. Os 10 GB continuam grátis. O excedente é cobrado por uso (exige conta Pro, Team ou Enterprise). Admins definem limite de tamanho e retenção em dias (padrões 10 GB e 7 dias). Se o orçamento acaba, o cache fica somente leitura. Fonte: <https://blog.github.com/changelog/2025-11-20-github-actions-cache-size-can-now-exceed-10-gb-per-repository/>. Preço de exemplo na doc: 50 GB custam US$ 2,80 por mês.
- Consequência para este repositório: o cache de 2,2 GB do Docker na ref da tag é lixo (ver item 9) e ocupa cota que a `main` precisa.

## 2. `Swatinem/rust-cache`

Fontes: <https://github.com/Swatinem/rust-cache> (README) e <https://raw.githubusercontent.com/Swatinem/rust-cache/master/action.yml>

- Salva `~/.cargo` (registry, cache, git, binários; exclui `registry/src`) e `./target` com **só as dependências**. Crates do workspace não entram por padrão (`cache-workspace-crates: false`). `cache-all-crates` padrão `false`.
- Chave = `prefix-key` (`v0-rust`) + ID do job (`add-job-id-key: true`) + versão e hash do rustc + hash de `Cargo.lock`, dos `Cargo.toml`, de `rust-toolchain` e de `.cargo/config.toml` + valores das variáveis de ambiente com prefixo `CARGO CC CFLAGS CXX CMAKE RUST`. Há restauração por fallback de um `Cargo.lock` anterior, então só as dependências alteradas recompilam.
- **Consequência de flags**: `RUSTFLAGS`, `CARGO_PROFILE_*` e `CARGO_INCREMENTAL` entram na chave (prefixos `RUST` e `CARGO`). Mudar qualquer um cria cache novo. Ao padronizar flags, faça numa mudança só e valide que PR, `develop` e release usam as mesmas.
- `shared-key` substitui a chave automática por job (estável entre jobs). `key` é somado à chave automática. Para compartilhar entre jobs, `shared-key` e `add-job-id-key: false`.
- `save-if` (padrão `true`): com `false`, só restaura. Padrão comum: `${{ github.ref == 'refs/heads/main' }}`. O Tauri salva só na `dev` e cita explicitamente a cota de 10 GB e o LRU (<https://github.com/tauri-apps/tauri/blob/dev/.github/workflows/test-core.yml>).
- `cache-on-failure` (padrão `false`): salva mesmo com job falho. Útil quando a compilação passa e só o teste falha.
- `cache-provider`: **`github` (padrão) e `warpbuild`**. O `action.yml` atual não lista `buildjet`.
- Define `CARGO_INCREMENTAL=0` sozinho. Antes de salvar, limpa binários pré-existentes, incrementais, não dependências e artefatos com mtime maior que 1 semana.
- Clippy e test **não compartilham** artefatos de forma útil **[não verificado em fonte]**: `cargo clippy` compila em modo `check` (metadados `.rmeta`), `cargo test` precisa de código gerado (`.rlib`/objetos) e com `RUSTFLAGS` e perfil diferentes. O README não trata disso. Um caso real: o freenet-core removeu o `shared-key` entre clippy e test porque as features e os alvos divergiam e causavam rebuild (<https://github.com/freenet/freenet-core/pull/1931>). Regra prática: se usar o mesmo `shared-key`, as flags, as features e o perfil devem ser idênticos, e mesmo assim o ganho é só nas dependências compiladas em `build`.

## 3. Compilação dupla clippy + test

- Sim, são duas compilações. Check (clippy) e build (test) geram artefatos diferentes. Dependências de terceiros são compiladas duas vezes (uma como metadado, outra como código), e os crates do workspace também **[não verificado em fonte]**.
- Opções:
  1. **Clippy só no Linux** (um SO, não três). Zed faz clippy em Linux, Windows e macOS (<https://github.com/zed-industries/zed/blob/main/.github/workflows/run_tests.yml>), mas o Bevy roda lints num job só de Linux (`cargo run -p ci -- lints`) e a matriz de 3 SOs só faz `test` (<https://github.com/bevyengine/bevy/blob/main/.github/workflows/ci.yml>). Esse é o padrão mais barato. Clippy no Windows e no macOS só pega erros de código `cfg(...)`.
  2. O Tauri nem roda clippy no `test-core.yml`: só `cargo test`/`build`/`check`.
  3. Rodar `cargo clippy` e `cargo test` em **jobs separados em paralelo**, cada um com a própria chave, em vez de em série no mesmo job. O tempo de relógio cai para o do mais lento.
  4. `cargo test --no-run` antes só ajuda a separar compilação de execução. Não elimina a duplicação clippy/test.
- A doc do Cargo mostra o job de warnings como `CARGO_BUILD_WARNINGS=deny` com `cargo clippy --all-targets --all-features --keep-going` (<https://doc.rust-lang.org/cargo/guide/continuous-integration.html>). `CARGO_BUILD_WARNINGS=deny` evita `RUSTFLAGS=-D warnings`, que muda a chave e invalida o cache (o Bevy usa `RUSTFLAGS=-C debuginfo=0 -D warnings` globalmente, o que é consistente entre jobs).

## 4. Ajustes recomendados

- `CARGO_INCREMENTAL=0`: o rust-cache já define. Zed, uv e Bevy também definem no workflow. Incremental só cria lixo no cache.
- Debug: o perfil `dev` tem `debug = true` (full) por padrão, e `test` herda do `dev` (<https://doc.rust-lang.org/cargo/reference/profiles.html>). Valores válidos: `0`, `"line-tables-only"`, `"limited"`. Reduzir o debug diminui o tamanho do `target` e o tempo de link e de cache.
  - Tauri: `CARGO_PROFILE_DEV_DEBUG=0` "para reduzir o tamanho do target e melhorar a eficiência do cache".
  - Bevy: `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0` e `RUSTFLAGS=-C debuginfo=0 -D warnings`.
  - Recomendação: `CARGO_PROFILE_DEV_DEBUG=line-tables-only` mantém backtraces com linha e ainda reduz bastante. `0` é o mais barato.
- Linker:
  - Linux: **desde o Rust 1.90.0 (2025-09-18) o `rust-lld` é o padrão em `x86_64-unknown-linux-gnu`**. Para desativar: `-Clinker-features=-lld`. Fontes: <https://blog.rust-lang.org/2025/09/18/Rust-1.90.0/> e <https://blog.rust-lang.org/2025/09/01/rust-lld-on-1.90.0-stable>. Não precisa configurar `mold` nem `lld`. Verifique que não existe `linker = "clang"` ou `-fuse-ld=...` em `.cargo/config.toml` anulando isso. Vale só para x86_64 Linux (não para `aarch64-unknown-linux-gnu`).
  - Windows (MSVC): o anúncio do 1.90 só trata de Linux x86_64. **[não verificado em fonte]** que `rust-lld` seja padrão no Windows MSVC. `link.exe` continua o padrão. Testar `-Clinker=rust-lld` ou `lld-link` é experimento, não recomendação.
  - macOS: `split-debuginfo` já é `unpacked` por padrão com debug ativo (doc de perfis). Com `debug=0` não há o que dividir.
- `CARGO_NET_GIT_FETCH_WITH_CLI=true`: só ajuda com dependências git grandes ou autenticação. Não é ganho de CI genérico. O uv usa `CARGO_NET_RETRY=10` e `RUSTUP_MAX_RETRIES=10` por robustez.
- Sparse registry: padrão desde o Cargo 1.70. Sem ação.
- `RUSTFLAGS` e perda de cache: ver item 2. O Zed e o uv não definem `RUSTFLAGS` globais nos workflows.

## 5. `cargo-nextest` vs `cargo test`

Fontes: <https://nexte.st/docs/design/why-process-per-test/> e <https://nexte.st/docs/ci-features/archiving/>

- A doc do nextest não traz números absolutos na página consultada. Diz que o modelo de um processo por teste custa mais em testes curtos e que a criação de processos é "bastante lenta no Windows", mas que o nextest costuma ser mais rápido no geral por tratar melhor os testes mais longos. O ganho depende da suíte. **Medir antes de adotar.**
- Compilar e executar separados: `cargo nextest archive --archive-file x.tar.zst` (tarball zstd com binários de teste e metadados, **sem o código-fonte**), depois `cargo nextest run --archive-file x.tar.zst`. Na outra máquina é preciso o mesmo commit, o nextest instalado (mesma versão) e `--workspace-remap <repo>`. O Cargo não é necessário lá.
- Particionar: `--partition hash:N/M` ou `count:N/M` (o uv usa `--partition hash:N/3` no Windows, <https://github.com/astral-sh/uv/blob/main/.github/workflows/test.yml>). A página de particionamento não foi lida em detalhe.
- Limitação: o nextest **não roda doctests**. Zed e outros rodam `cargo test --doc` à parte.
- Uso real: Zed usa `cargo nextest run --workspace --no-fail-fast` e roda só os testes dos reverse dependencies dos crates alterados. uv usa nextest sem separar build e execução (compila dentro do `nextest run`).

## 6. `sccache` com backend GHA

Fonte: <https://github.com/Mozilla-Actions/sccache-action>

- Configuração: `SCCACHE_GHA_ENABLED=true` e `RUSTC_WRAPPER=sccache`. Exige sccache v0.11.0 ou superior.
- O README não trata de `CARGO_INCREMENTAL`, de migração do cache v2 nem de tamanho. **[não verificado em fonte]**: o sccache não cacheia crates com `incremental` e alguns tipos de crate (`bin`, `proc-macro`, build scripts com link dinâmico) não são cacheáveis, e cacheia por unidade de compilação (mais granular que o rust-cache, que cacheia o diretório `target`).
- Quando compensa: workspace que muda muito o `Cargo.lock` (o rust-cache invalida e recompila só o delta por fallback, o sccache acerta unidade a unidade) e muitos jobs/alvos diferentes que repetem a mesma unidade. Quando não compensa: cota de 10 GB já cheia, pois o sccache GHA grava no mesmo cache e disputa a cota. O Zed usa sccache, mas com bucket R2 próprio, não GHA. Nenhum dos quatro projetos pesquisados (Zed, uv, Tauri, Bevy) usa sccache com o backend GHA.
- Veredito: manter `rust-cache` com `save-if` correto. Reavaliar sccache só se o rust-cache correto ainda não resolver.

## 7. Pular trabalho e o que cada projeto faz

- `concurrency` com `cancel-in-progress`: padrão em todos. Tauri cancela por ref. uv usa grupo com workflow, ref e número do PR ou SHA, com `cancel-in-progress: true`. Zed e Bevy **não cancelam** em `main`/`merge_group`/`push` (Zed: grupo por commit em `main`; Bevy: `cancel-in-progress` só em `pull_request`). Essa distinção importa: não cancele a execução de release/main.
- Filtro de caminhos:
  - Tauri: `paths:` no `pull_request` (inclui `crates/**`, `Cargo.toml`, `Cargo.lock`, exclui crates não relacionados).
  - Zed: job `orchestrate` que compara com o merge-base, mapeia diretórios para pacotes e roda só os testes dos reverse dependencies. Mudanças em toolchain, `.cargo/`, `.github/` ou `Cargo.toml`/`Cargo.lock` raiz rodam tudo.
  - uv: job `plan` (workflow reutilizável) gera saídas (`test-code`, `test-macos`, `build-docker`, `save-rust-cache`...) que condicionam jobs, além de rótulos de PR (`build:release`, `test:integration`).
  - Cuidado: `paths:` num workflow com check obrigatório deixa o check "pendente" para sempre. Use `dorny/paths-filter` ou job `plan` e um job final agregador (`required-checks-passed` no uv, `tests_pass` no Zed).
- Matriz reduzida em PR e cheia depois:
  - Zed no `merge_group`: só `orchestrate`, estilo, clippy Linux, dependências, remote-server Linux e testes de extensões. Windows e macOS e os testes completos ficam fora da fila.
  - uv: macOS só quando `test-macos` (saída do `plan`). Linux rápido e grande, Windows particionado em 3.
  - Bevy: matriz de 3 SOs só para `build`/test. Tudo mais em `ubuntu-latest`. Roda `merge_group` completo.
  - Tauri: Windows, Linux e macOS com `cargo test`, `fail-fast: false`, sem clippy.
- Merge queue (<https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue>): o workflow precisa do gatilho `merge_group` ou o check obrigatório nunca reporta e o merge falha. A fila testa o PR contra a base mais atual e contra os PRs à frente dele. Isso substitui "branch atualizada antes do merge" e é o motivo de rust-lang (bors), Zed e Bevy rodarem o CI pesado **uma vez** no merge group e um subconjunto leve no PR. Há o ajuste "Build concurrency" para limitar execuções simultâneas.
- Cache por projeto:
  - Tauri: `Swatinem/rust-cache@v2` por alvo, **salva só na `dev`** (a branch padrão deles), PRs só leem. Binário `cross` em `actions/cache` separado.
  - Bevy: `actions/cache/restore` sem nunca salvar nos jobs. Um workflow à parte (`update-caches.yml`, não lido) cria os caches. Chave com SO, toolchain, alvo e hash de `**/Cargo.toml`, com `restore-keys`.
  - Zed: sccache em bucket R2 e Namespace, sem rust-cache. Limpa o `target` se passar de um limite.
  - uv: `rust-workspace-cache` da Astral (envolve o rust-cache), `save-if` só em `main` no Linux e só quando `save-rust-cache` é verdadeiro. Release e `test-publish` usam `cache-mode: none`.
  - Runners: Zed, uv e Bevy usam runners próprios ou pagos (Namespace, Depot, self-hosted). Só Bevy e Tauri usam os grátis do GitHub.
- Para este repositório: o fluxo `feat→develop` e `develop→main` duplica a mesma compilação em três momentos (PR, push em develop, PR de develop para main). Em PR para `main` dá para só validar com o que já passou em `develop` (a mesma árvore), e rodar o pesado uma vez só.

## 8. Release rápida

- Padrão de cache: **salvar o cache de release na branch padrão** (job que roda em `push` na `main`, ou `schedule`/`workflow_dispatch` na `main`) com `shared-key` de release, e a tag **só restaura** (`save-if: false`). Pelo item 1, a tag lê da padrão, e a tag em si nunca serve a outra tag. A chave de release deve ter as mesmas flags/perfil que a tag usará (item 2).
- Hoje a release usa `save-if: false` sem nada salvo em lugar algum, e por isso compila do zero. A correção é salvar na `main`.
- `cargo-dist`: gera o `release.yml` (plan, build por plataforma, publish, announce) e roda o build de PR só se pedido, pois "é lento e desperdício". A página não trata de cache (<https://axodotdev.github.io/cargo-dist/book/introduction.html>). Não resolve o cache por si, e substituir instaladores Inno/`.dmg`/`.deb`/`.rpm` já existentes seria trabalho grande. Só avaliar.
- `profile.release`: `lto` e `codegen-units = 1` aumentam muito o tempo de compilação **[não verificado em fonte]**. Usar o perfil pesado só na release final e um perfil de CI mais barato (`lto = "off"`/`"thin"`, `codegen-units` maior) onde não é necessário otimizar. O uv usa perfil próprio `fast-build-nightly` para testes (definido fora do arquivo lido).
- Compilar CLI e app num único `cargo build --release -p app -p dbml-cli` aproveita o mesmo grafo de dependências e roda uma vez só o link das dependências em comum (menos trabalho que dois `cargo build` separados). Em alvos distintos da CLI (5 alvos), cada alvo é um `target` diferente e tem o próprio cache (chave por alvo).
- Evitar `cargo build --release` repetido nos 3 SOs sem cache: o ganho vem do cache da `main` e de reaproveitar a CI de `main` (se a CI de `main` já compilou com o mesmo perfil, a tag restaura).

## 9. Docker buildx `type=gha,mode=max` na ref da tag

Fontes: <https://docs.docker.com/build/cache/backends/gha/> e <https://docs.docker.com/build/cache/backends/registry/>

- Pelas regras do item 1, o cache gravado na ref de uma tag **não é restaurado por outra tag**. Logo, cache de tag não ajuda a próxima release. Só a branch padrão é lida por todas as refs. É a causa dos 2,2 GB inúteis.
- O escopo padrão do backend GHA é `buildkit`. Builds que dividem o escopo se sobrescrevem. Use `scope` único por imagem.
- `mode` padrão é `min` (exporta só as camadas da imagem final). `max` exporta todas as camadas de todos os estágios, bom para multi-stage. A doc do `gha` não define a diferença, a do `registry` sim.
- O Docker recomenda o backend GHA só se o uso couber nos limites do GitHub, e informa que muitas consultas podem bater no limite de taxa (passar `ghtoken` e `repository` reduz as chamadas).
- Alternativas:
  1. `type=registry,ref=ghcr.io/<owner>/<img>:buildcache,mode=max` no GHCR. Não usa a cota de 10 GB do Actions, é lido por qualquer ref e persiste. `ref` precisa ser diferente da imagem publicada. Se o `cache-from` não existir, o build segue.
  2. `type=gha,mode=min,scope=<img>` só a partir da `main`.
  3. Se a imagem do Docker só empacota binários já compilados nos jobs de release (`COPY` de artefato), não há o que cachear. É a opção mais barata, e elimina o cache.
- Recomendação: registry no GHCR (ou sem cache de build, se o Dockerfile só copia o binário).

## 10. Runners

Fonte: <https://docs.github.com/en/actions/reference/runners/github-hosted-runners> (repositório público: padrão é grátis e ilimitado)

| Rótulo | vCPU | RAM | Arquitetura |
|---|---|---|---|
| `ubuntu-latest`, `ubuntu-24.04`, `ubuntu-22.04` | 4 | 16 GB | x64 |
| `ubuntu-24.04-arm`, `ubuntu-22.04-arm` | 4 | 16 GB | arm64 |
| `windows-latest`, `windows-2025`, `windows-2022` | 4 | 16 GB | x64 |
| `windows-11-arm` | 4 | 16 GB | arm64 |
| `macos-latest`, `macos-15`, `macos-26` | 3 (M1) | 7 GB | arm64 |
| `macos-15-intel`, `macos-26-intel` | 4 | 14 GB | Intel |
| `ubuntu-slim` | 1 | 5 GB | x64 (contêiner, timeout de 15 min) |

- Runners ARM (`ubuntu-24.04-arm`, `windows-11-arm`) estão no conjunto padrão, portanto são grátis em repositório público. Os "larger runners" (mais vCPU e RAM) só existem para organizações nos planos Team e Enterprise Cloud, e a página não traz o preço.
- O macOS `macos-latest` tem só 3 vCPU e 7 GB: compilar GPUI nele é lento. Cota de disco de 14 GB em todos.
- Cuidado: o rótulo `macos-13` não aparece na página atual. Se ainda for usado para o macOS Intel, trocar por `macos-15-intel`.

## Recomendação para este repositório

| # | Item | Ganho estimado | Risco |
|---|---|---|---|
| 1 | Salvar o cache de release na `main` (`save-if: github.ref == 'refs/heads/main'`, `shared-key` de release com as mesmas flags). Tag só restaura | Release de ~27 min para algo próximo de 10 a 15 min (estimativa, depende do cache acertar) | Baixo. Exige chave idêntica (flags/perfil/toolchain) entre `main` e tag |
| 2 | Remover o `cache-to type=gha,mode=max` da tag. Usar `type=registry` no GHCR ou sem cache | Libera 2,2 GB da cota; elimina cache inútil | Baixo |
| 3 | Rodar clippy só no Linux. Windows e macOS rodam só `test` | Corta uma compilação `check` completa em 2 SOs (maior ganho no Windows, ~16 min frio) | Médio: erros de clippy em `cfg(windows)`/`cfg(macos)` deixam de ser pegos. Mitigar com `cargo check` no alvo ou clippy semanal |
| 4 | Separar clippy e test em jobs paralelos, cada um com chave própria | Tempo de relógio cai para o do mais lento | Baixo. Mais entradas no cache (cota) |
| 5 | Concorrência com `cancel-in-progress` só em PR, nunca em `main`/release | Evita execuções redundantes ao empurrar de novo | Baixo |
| 6 | Não repetir o CI completo no PR `develop→main` (mesma árvore já validada), ou usar `merge_group` com subconjunto leve | Elimina 1 das 3 execuções completas (a maior parte da hora perdida) | Médio: exige ajustar a proteção de branch e checks obrigatórios (job agregador) |
| 7 | `CARGO_PROFILE_DEV_DEBUG=line-tables-only` (ou `0`) e `CARGO_PROFILE_TEST_DEBUG` igual, `CARGO_INCREMENTAL=0` | Cache menor, link e upload mais rápidos | Baixo. Muda a chave uma vez. Menos informação de debug |
| 8 | Filtro de caminhos (`dorny/paths-filter`/job `plan`) com job agregador obrigatório | Alto em mudanças só de docs/web | Médio: o check obrigatório pode ficar pendente se mal feito |
| 9 | `cargo-nextest` (+ `--partition` no Windows) | Incerto: depende da suíte; pode piorar em testes curtos no Windows | Baixo. Não roda doctests |
| 10 | `sccache` GHA | Incerto | Médio: disputa a cota de 10 GB. Adiar |
| 11 | Perfil de CI com `lto = "off"` e `codegen-units` maior onde a otimização final não importa; `lto`/`codegen-units=1` só na release | Médio na release | Médio: o binário de release precisa do perfil final |
| 12 | `cache-workspace-crates` | Pequeno: crates do workspace mudam em quase todo PR | Baixo |
| 13 | Elevar o limite do cache (pago, desde 2025-11-20) | Evita despejo LRU entre OSes e perfis | Baixo. Custa por GB |
| 14 | Trocar `macos-13` por `macos-15-intel` se ainda existir; avaliar `ubuntu-24.04-arm` e `windows-11-arm` para os alvos de CLI arm | Evita runner inexistente; compila arm nativo | Baixo |
