# Auto-update do App Desktop

O App Desktop se atualiza sozinho, no modelo do Zed: checa ao abrir e a cada hora, baixa, verifica, instala os
arquivos na hora e mostra **Reiniciar para atualizar** na title bar. Só o desktop tem o mecanismo, mas a **CLI `dbml`
vai dentro do pacote do app em todos os sistemas e é atualizada junto com ele** (revogação de 2026-12-09, no
[ADR 0010](../openspec/adr/0010-auto-update-desktop.md)); a extensão do VS Code fica de fora (atualiza pelo
Marketplace) e exige `dbml >= 0.7.0`. É uma exceção consciente à sincronia das três modalidades, registrada no ADR.

Este documento descreve o comportamento **que existe no código** da branch `feat/auto-update-desktop`. O que ainda
não existe ou não foi verificado está marcado como lacuna, "não verificado" ou "pendente". A parte de interface
(textos, ações, paleta) está em [05-ux.md](05-ux.md#atualização-do-app-desktop). A pesquisa que embasou o desenho,
com o código do Zed fixado em um commit, está em [pesquisa/auto-update-desktop.md](pesquisa/auto-update-desktop.md).

Nesta página:

- [Como funciona](#como-funciona)
- [Configuração](#configuração)
- [Privacidade](#privacidade)
- [Segurança](#segurança)
- [Procedimento de retirada de release](#procedimento-de-retirada-de-release)
- [Rotação e backup das chaves](#rotação-e-backup-das-chaves)
- [Política de compatibilidade](#política-de-compatibilidade)
- [Se o relançamento falhar](#se-o-relançamento-falhar)
- [Notas de release da 0.4.0](#notas-de-release-da-040)
- [Limitações conhecidas](#limitações-conhecidas)
- [Arquivos e crates](#arquivos-e-crates)
- [Dependências novas](#dependências-novas)
- [Testes manuais pendentes](#testes-manuais-pendentes)
- [Lacunas entre o spec e o código](#lacunas-entre-o-spec-e-o-código)

## Como funciona

### Ciclo

1. **Quando.** Uma thread própria (`dbm-updater`) faz a primeira checagem **assim que o app abre** e depois uma a
   cada 1 h, contada do início da última tentativa (sucesso ou falha: não há retentativa antecipada). A checagem
   manual tem prioridade. Nada disso roda na thread da interface nem no frame loop. Se o sistema foi suspenso (o
   relógio de parede avança mais de 30 s além do monotônico), só as fases de rede recomeçam, nunca a instalação.
2. **Uma rodada**, nesta ordem: política (`auto_update` e razões de desativação) → plataforma suportada → **trava
   entre instâncias** → limpeza de órfãos com mais de 24 h → manifesto → assinatura → regra de versão →
   artefato da plataforma → download → SHA-256. Se qualquer passo falha, nada é instalado.
3. **Instalar na hora.** Depois de baixar e verificar, o instalador da plataforma roda imediatamente, sem esperar o
   reinício. Antes de montar, extrair ou executar o artefato, o SHA-256 é recalculado.
4. **Reiniciar.** A versão nova só roda depois de reiniciar (**Reiniciar para atualizar**); no Windows, sair do app
   também conclui a troca.
5. **Aviso pós-reinício.** O processo que instalou grava `update-notice.txt` na pasta de configuração com a versão e
   o link das notas; o processo novo lê, apaga e mostra "Atualizado para X". O aviso só vale se a versão em execução
   for a gravada.

A atualização só é instalada se a versão do manifesto for **maior** (semver) que a em execução e que a versão que este
processo já instalou e aguarda reinício. Não há rebaixamento.

### Máquina de estados

`UpdateStatus` (crate `updater`): não existe "baixada mas não instalada".

| Estado | Significado | Sai por |
|---|---|---|
| `Idle` | repouso | `begin_check` |
| `Checking` | consultando o manifesto | `found_update`, `no_update` ou `fail` |
| `Downloading(v)` | baixando e verificando | `download_verified` ou `fail` |
| `Installing(v)` | instalando os arquivos | `installed` ou `fail` |
| `Updated(v)` | instalada, falta reiniciar | nova checagem |
| `UpToDate` | checagem **manual** sem novidade (visível por 4 s) | `dismiss` |
| `Errored` | falha em operação **manual** | `dismiss` ou nova checagem |

A checagem automática que falha volta a repouso em silêncio; a manual vira `Errored`. Falha na fase `Installing`
**invalida** a pendência anterior (os arquivos podem ser uma mistura de versões, então a UI não oferece reiniciar);
falha em `Checking` ou `Downloading` não toca no disco e a mantém.

### Por plataforma

| | Windows | macOS (Apple Silicon) | Linux (x86_64) |
|---|---|---|---|
| Artefato | `db-modeling-windows-setup.exe` | `db-modeling-macos-arm64.dmg` | `db-modeling-linux-x86_64.tar.gz` |
| Onde atualiza | a pasta do app (`{app}`), instalação **por usuário** | o bundle em execução (`DB Modeling.app`) | `<prefixo>/db-modeling.app` |
| Como instala | instalador Inno com `/verysilent /update=true /nocloseapplications /norestart`, que grava em `{app}\install` e cria `{app}\updates\versions.txt` | `hdiutil attach -nobrowse -readonly -plist -mountroot <updates/db-modeling-update-pid>`, `rsync -av --delete --exclude "Icon?"` do `.app` montado sobre o bundle, `hdiutil detach -force` sempre | `tar -xzf ... --no-same-owner` em diretório privado, recusa qualquer symlink e roda `rsync -av --no-links --delete db-modeling.app <prefixo>/` |
| Quem faz a troca final | o **helper** (`tools\auto_update_helper.exe`) | o próprio `rsync` | o próprio `rsync` |
| Verificação extra | Authenticode do instalador (SignPath, pelo SO) | `codesign --verify --deep --strict` e Team ID do manifesto, **só** se o manifesto traz `team_id` (build assinado) | confere que o tarball traz `db-modeling.app/bin/db-modeling` e zero symlinks antes de tocar no prefixo |
| Reinício | `auto_update_helper.exe --launch true --wait-pid <pid>` e o app sai | processo curto `db-modeling --relaunch-after <pid>`, depois `cx.quit()` | igual ao macOS |
| Ao sair sem reiniciar | o app inicia `auto_update_helper.exe --launch false --wait-pid <pid>` e encerra | nada (os arquivos já foram trocados) | nada |
| Nunca | UAC nem `/ALLUSERS` | copiar antes de a assinatura passar (quando há `team_id`) | usar root, `sudo`, `pkexec`, `apt` ou `dnf` |

**Windows em detalhe.** O helper cobre `db-modeling.exe`, `dbml.exe`, `icon.ico` e o próprio helper. Antes de trocar,
espera o PID do app (até 30 s; estourar o prazo não é erro) e pede ao Restart Manager que libere `db-modeling.exe`.
Cada job (mover o antigo para `old\`, mover o novo de `install\`, apagar `updates`, `install` e `old`) tem prazo de 2 s
e repete a cada 50 ms em erro de E/S. Se um job falha, desfaz os anteriores em ordem inversa e **não relança**. Se
`dbml.exe` está em uso (`dbml run` aberto), é uma falha limpa com mensagem própria e o app anterior fica intacto. O
helper mostra a janela "Atualizando…" e, em falha, uma caixa de erro em pt-BR ou en (pelo idioma do Windows), e anota
tudo em `tools\auto_update_helper.log`. O instalador silencioso tem prazo de 10 minutos; passado disso o app o encerra
e a atualização falha.

**Instalação pendente na abertura (Windows).** Se o app foi encerrado sem passar pelo helper (queda de energia,
`kill`), o próximo início confere o disco: flag e `install\` presentes viram "Reiniciar para atualizar"; troca
interrompida (`old\` presente) é revertida a partir de `old\`; restos sem flag são apagados.

**Quando a atualização fica indisponível por layout (Linux).** O Linux só atualiza se o executável em uso estiver em
`<prefixo>/db-modeling.app/bin/db-modeling` e o prefixo não for de sistema (`/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`,
`/etc`, `/var`, `/boot`, `/snap`). Fora disso (build de desenvolvimento, `/usr/bin` de pacote) o app não baixa nem
copia nada, e a UI diz o motivo: "Só a instalação pelo install.sh se atualiza sozinha; atualize manualmente" (fora do
layout) ou "Instalado numa pasta do sistema; atualize pelo gerenciador de pacotes ou pelo install.sh" (layout num
prefixo de sistema). Precisa de `tar` e `rsync` no `PATH`; sem eles a falha vira "Falha ao atualizar" na checagem manual. O
`.desktop`, os ícones e o symlink `~/.local/bin/db-modeling` são do `install.sh`; o updater só troca a pasta
`db-modeling.app`.

**macOS: instalação pelo `.pkg` (pede a senha).** A política classifica a instalação do macOS numa fonte só
(`updater::policy::install_kind`). Quando o bundle em execução é exatamente `/Applications/DB Modeling.app`, é do
`root` e `pkgutil --file-info` o atribui a `com.dbmodeling.app`, o tipo é `Package`. Esse teste vem antes da sonda de
escrita, então funciona também para usuário sem admin. Nesse tipo:

1. A rodada baixa o `db-modeling-macos-arm64.pkg` (plataforma `macos-aarch64-pkg` do manifesto), verifica e para em
   **pronta para instalar** (`ReadyToInstall`), soltando a trava. A rodada automática nunca pede senha.
2. O usuário instala pelo controle da barra de título ou pela command palette ("Instalar atualização (pede a senha)").
   O worker pega a trava de novo e confere o SHA do arquivo no cache.
3. O app roda `/usr/bin/osascript` com uma fonte fixa e os dados só em `argv`. O `do shell script … with
   administrator privileges` executa, com `env -i` e `PATH` fixo, um script com caminhos absolutos. O script copia o
   `.pkg` para uma pasta `0700` do root em `/private/var/tmp` e confere ali o SHA-256 do manifesto (saída 10) e, em
   build assinado, o Team ID por `pkgutil --check-signature` (saída 11). Depois roda `installer -pkg … -target /`
   (saída 12 em erro).
4. Protocolo: o `osascript` imprime `0` (ok), `-128` (senha cancelada ⇒ volta a "pronta", sem pedir de novo) ou outro
   código (falha, com log). Em falha de elevação (12, `-600xx`, `osascript` indisponível), a UI oferece abrir o `.pkg`
   no Installer.app.
5. Com saída `0`, só conta como instalado se o `Info.plist` de `/Applications/DB Modeling.app` e o
   `pkgutil --pkg-info com.dbmodeling.app` mostram a versão nova (e, com `team_id`, o `codesign` passa). Senão:
   "O instalador terminou, mas a versão não mudou", sem "Reiniciar".

O `.pkg` é gerado **não relocável** (`BundleIsRelocatable=false` no component plist), e o CI falha se o `PackageInfo`
tiver `<relocate>`. Sem isso, o `installer` poderia atualizar outra cópia do app achada pelo `CFBundleIdentifier`. Fechar
o app com o diálogo de senha aberto encerra o `osascript`. O bundle continua do `root` e o recibo continua coerente.

**Trava entre instâncias.** O app aceita várias janelas e processos, então o updater toma uma trava de arquivo
exclusiva em `<cache>/db-modeling/updates/lock` (`%LOCALAPPDATA%`, `~/Library/Caches` ou `$XDG_CACHE_HOME`/`~/.cache`).
Quem não a obtém pula a rodada e, se foi uma checagem manual, mostra "Outra janela já está verificando atualizações".
Essa pasta `updates/` do cache é a única que a limpeza de órfãos toca; ela **não** é a pasta `updates\` do Windows em
`{app}`, que é do helper.

## Configuração

### `auto_update`

Preferência booleana em `settings.txt`, padrão **ligada**: `auto_update=false` desliga a checagem automática (nenhuma
requisição). A checagem manual continua funcionando. É um interruptor nas configurações (**Atualizar automaticamente**),
uma ação na paleta (`ToggleAutoUpdate`) e vale na hora, sem reiniciar. Só o valor `false` desliga: qualquer outro texto
mantém o padrão. Local do arquivo: `%APPDATA%\db-modeling\settings.txt`, ou `$XDG_CONFIG_HOME/db-modeling/settings.txt`,
ou `~/.config/db-modeling/settings.txt` (também no macOS).

### Razões de desativação e precedência

Uma razão de desativação vem do **ambiente**, não da preferência. Enquanto existir, não há checagem nenhuma (nem
manual) e a UI mostra o texto no lugar da ação, com o link para as Releases. Ordem de precedência
(`updater::policy::disabled_reason`; a primeira que valer ganha):

1. Variável **`DBM_UPDATE_EXPLANATION`** (não vazia): override do usuário ou do empacotador; o valor é o texto mostrado.
2. Sistema operacional ou arquitetura sem política conhecida.
3. Linux: nenhuma razão de ambiente. A decisão é o tipo de instalação, descrito abaixo. Até a v0.4.0 os `.deb`/`.rpm`
   instalavam `/usr/lib/db-modeling/update-explanation`, que desligava o updater; os pacotes novos não o trazem mais
   (quem tem a v0.4.0 roda `scripts/migrate-package.sh` uma vez).

**Linux por `.deb`/`.rpm`.** Se o executável não está no layout do tarball nem em prefixo de sistema recusado, o app
consulta `dpkg -S <exe>` e depois `rpm -qf <exe>`. Achando o pacote, usa a plataforma `linux-x86_64-deb` ou
`linux-x86_64-rpm` do manifesto, baixa e verifica (sha256 + minisign) e instala com `pkexec dpkg -i <arquivo>` ou
`pkexec dnf install -y <arquivo>`; o polkit pede a senha e o app nunca a vê. Sem `pkexec` no PATH o updater fica
indisponível e a UI aponta a página de Releases. Limites conhecidos: o `dpkg -i` não resolve dependências novas, e o
arquivo baixado fica no cache do usuário até o root o ler (janela de TOCTOU a decidir no code-review).
5. Windows ou macOS com o local do app indeterminável (macOS: binário fora de um `.app`). A política **falha fechada**.
6. **Windows** instalado pela **Microsoft Store** (o processo tem identidade de pacote MSIX,
   `GetCurrentPackageFullName`): razão `StorePackage`. A Store atualiza o app; ele não troca o próprio binário (a pasta
   `WindowsApps` é somente leitura e a política da Store proíbe). Vem antes da regra seguinte porque o pacote fica em
   `%ProgramFiles%\WindowsApps`. A instalação pelo `.exe` (Inno Setup) não tem identidade de pacote e segue se
   atualizando sozinha.
   **Windows** com o diretório do app sob `%ProgramFiles%` (`ProgramFiles`, `ProgramFiles(x86)` ou `ProgramW6432`).
7. **macOS** com o bundle sob App Translocation (`/AppTranslocation/` no caminho).
8. **Sem escrita** onde o app seria atualizado. No Windows, a sonda é um arquivo criado na pasta do app. No macOS são
   duas sondas, e as duas precisam passar: (a) um arquivo de sonda na pasta **pai** do bundle (o `rsync` pode precisar
   recriar o `.app`); (b) varredura da árvore do bundle, sem seguir links simbólicos, em que **cada diretório**
   (a raiz inclusive) precisa de `faccessat(W_OK, AT_EACCESS)` (uid efetivo) **e** ser do usuário efetivo (ou o
   processo ser `root`): o `rsync -a` aplica `utimes`/`chmod` nos diretórios, e `utimes(2)` exige ser o dono, então
   um diretório gravável só pelo grupo (`root:admin 775`) falharia. Além disso, nenhuma entrada (arquivo, diretório ou
   link) pode ter flag imutável ou só-anexar (`UF_IMMUTABLE`, `SF_IMMUTABLE`, `UF_APPEND`, `SF_APPEND`, via
   `st_flags`). A sonda (b) nunca cria arquivos dentro do `.app`, para não quebrar o selo do `codesign`. Qualquer erro
   de leitura da árvore conta como não atualizável. São aproximações: ACLs, volumes somente leitura, cotas e o TCC
   "App Management" (macOS 13+) podem divergir do resultado real.
9. **macOS, instalação gerenciada** (`SystemManaged`): o bundle não é a instalação do `.pkg` (ver acima; esse caso é
   elegível e se atualiza pedindo a senha), a sonda (b) falha **e** o dono da **raiz** do bundle não é o usuário
   efetivo. Exemplos: cópia de outro usuário, cópia do root fora de `/Applications`, recibo removido com
   `pkgutil --forget`. A UI diz "Instalado por outro usuário: peça a ele para atualizar, ou reinstale pelo .dmg ou pelo
   .pkg" e nenhum download acontece. Se o dono da raiz é o usuário atual mas a
   árvore falha (ACL, flag imutável, volume somente leitura), a razão continua `NotWritable`.

Combinação de `auto_update` e razão: automática só com `auto_update` ligado **e** nenhuma razão; manual só com nenhuma
razão.

### Gancho de teste: `DBM_UPDATE_URL`

`DBM_UPDATE_URL` (origem HTTP local que substitui `https://github.com/...`) e `DBM_UPDATE_TEST_PUBLIC_KEY` (chave
pública de teste no lugar das embutidas) **só existem em `debug_assertions` ou com a feature `harness`**. Em release o
código nem é compilado. O teste `crates/updater-net/tests/release_has_no_hook.rs` (rodar com
`cargo test -p updater-net --release`) varre o binário atrás dos nomes; o `release.yml` não pode habilitar `harness`
(conferir com `grep -n harness .github/workflows/release.yml`). Nunca documente o gancho como recurso de usuário.

## Privacidade

- **O que sai.** Requisições HTTPS ao GitHub: o manifesto (`.../releases/latest/download/latest.json`), a assinatura
  (`latest.json.sig`) e, havendo versão nova, o artefato. O cabeçalho identificador é
  **`User-Agent: db-modeling-updater/<versão do app>`**. Quando se aplicam, vão também `If-None-Match` (o `ETag` do
  manifesto) e `Range` (retomar um download interrompido).
- **O que não sai.** O código **não envia** SO nem arquitetura (o manifesto traz todas as plataformas e o app escolhe a
  sua localmente), identificador de máquina ou de usuário, telemetria, caminhos, nomes de arquivo ou qualquer
  conteúdo de esquema. O `metrics_id`/`system_id` do Zed não foi copiado.
- **O que o servidor vê de qualquer forma.** O endereço IP, o nome do host (SNI do TLS) e o que o GitHub registra em
  suas próprias Releases (contagem de downloads, por exemplo). Os redirecionamentos do GitHub podem levar a hosts
  `*.githubusercontent.com`, que também veem o IP.
- **Proxy e certificados.** Honra `HTTPS_PROXY` (ou `https_proxy`) e usa as raízes de certificado do sistema
  (`rustls-native-certs`). Não lê `HTTP_PROXY`, `ALL_PROXY` nem `NO_PROXY`. Proxy com autenticação: não verificado.
- **Primeira checagem sem consentimento.** Com a preferência padrão (ligada), a primeira consulta sai ao abrir o app,
  como no Zed. Quem quer evitar isso precisa desligar antes da primeira abertura (edite `settings.txt` com
  `auto_update=false`) ou definir `DBM_UPDATE_EXPLANATION`.
- **Como desligar.** (a) Configurações → **Atualizar automaticamente** (e a ação na paleta); (b) `auto_update=false`
  em `settings.txt`; (c) `DBM_UPDATE_EXPLANATION` com um texto qualquer, que desliga também a checagem manual.
  Desligar (a) ou (b) **não** impede a checagem manual, que consulta o servidor quando o usuário pede.

## Segurança

O Zed só confia em TLS; o nosso download vem de uma Release do GitHub, então o desenho acrescenta verificação própria.

- **Manifesto assinado com minisign (Ed25519).** O app só confia em `latest.json` cuja assinatura (`latest.json.sig`, o
  arquivo de assinatura completo de 4 linhas) for válida para **uma de duas chaves públicas embutidas**: a primária e
  a reserva (privada só offline), em `crates/updater/src/constants.rs`. A assinatura é verificada sobre os **bytes
  exatos** baixados, **antes** de interpretar o JSON.
- **SHA-256 do artefato.** Conferido ao baixar e **recalculado imediatamente antes** de montar, extrair ou executar.
  Divergência apaga o arquivo e a rodada falha.
- **macOS.** O download por `ureq` não recebe quarentena, então o Gatekeeper não confere nada: a nossa verificação é
  o único portão. Com `team_id` no manifesto (build assinado), `codesign --verify --deep --strict` e o Team ID do `.app`
  montado precisam bater **antes de qualquer cópia**; depois da cópia o bundle é conferido de novo. Sem `team_id`
  (build sem assinatura) a verificação é pulada.
- **Rebaixamento recusado.** Só instala semver estritamente maior que a versão em execução e que a já instalada
  aguardando reinício.
- **URLs.** Só HTTPS. Hosts permitidos: `github.com` e `*.githubusercontent.com`. Redirecionamentos são seguidos à
  mão (no máximo 5) e a política é aplicada a **cada salto**. O `url` de cada ativo e o `notes_url` do manifesto
  precisam começar por `https://github.com/dbmodeling/dbml/releases/` (`RELEASES_URL_PREFIX`, o mesmo prefixo que o
  aviso pós-reinício aceita) e não podem ter `%`, `\`, `@`, `..` nem `//` no restante. Um `notes_url` fora das
  Releases invalida o manifesto inteiro.
- **Limites.** Manifesto até 64 KiB, assinatura até 8 KiB, artefato até 512 MiB, espaço livre mínimo de 1 GiB.
  Timeouts: conexão e DNS 10 s, leitura e escrita 30 s, requisição pequena 30 s no total.
- **Diretório de downloads privado.** `0700` em Unix (arquivos `0600`); no Windows, uma DACL só do dono e do SYSTEM
  (**não verificado em Windows**). O `.part` nunca é usado como pronto.
- **Esquema desconhecido do manifesto** é ignorado como "sem atualização".
- **Binários do Windows.** O helper e o instalador são assinados pelo SignPath no `release.yml`; o helper é assinado
  **antes** de ser embutido no instalador.
- **Não coberto:** replay ou freeze do manifesto. Um manifesto antigo e válido continua aceito (não há `expires`) e só
  é barrado pela regra de versão. Fica para depois da v1.

## Procedimento de retirada de release

Sem rebaixamento, **não existe "desinstalar" uma versão ruim nos clientes**: quem já a instalou só sai dela com uma
versão **maior**. O job `publish` do `release.yml` gera e assina `latest.json`, sobe tudo como Release **rascunho**,
confere o rascunho com `scripts/verify-update-manifest.sh` e só então publica; esse job **ainda não rodou no Actions**
(o ensaio é do ticket 10), então os passos abaixo são o desenho, não um procedimento ensaiado.

1. **Conter (parar novas instalações da versão ruim `X`).** O app lê `releases/latest/download/latest.json`, ou seja,
   o manifesto da Release "latest" (a mais recente que não é rascunho nem pré-release). Duas formas, que podem ser
   combinadas:
   - marcar a Release `X` como **pré-release** na página do GitHub: pelo comportamento do GitHub, `latest` volta a
     apontar para a Release anterior (a ser confirmado no ensaio do ticket 10);
   - **regenerar o manifesto** da Release `X` apontando para a versão anterior `X-1` e assiná-lo de novo (só o CI tem
     a chave primária; precisa de um job de regeneração manual, **a criar**). Quem está em `X-1` não vê novidade; quem
     já está em `X` também não, porque não há rebaixamento.
2. **Corrigir.** Publicar uma versão **corretiva** com semver maior (`X+1`). É o único caminho que alcança quem
   instalou `X`. Antes, ensaiar com Release rascunho (o rascunho só vira público no último passo, para `latest.json` não
   apontar para ativo que não existe).
3. **Avisar.** Editar as notas da Release `X` (e abrir uma issue fixada) dizendo o que está errado e que `X+1` corrige.
4. **Se a falha impede o próprio updater de rodar** na versão `X`, o usuário precisa instalar `X+1` à mão (instalador
   da página de Releases ou `scripts/install.sh`), como na 0.3.x → 0.4.0.
5. **Não** apagar a Release `X`: quem a instalou precisa achar as notas e o aviso; prefira marcá-la como pré-release e
   deixar o aviso nas notas.

## Rotação e backup das chaves

**Chaves.** Dois pares minisign. A **primária** assina os manifestos no CI; sua privada fica no segredo
**`UPDATER_SIGNING_KEY`** do GitHub Actions. A **reserva** nunca vai ao CI: sua privada existe **só offline**. As duas
públicas estão embutidas no app e basta uma validar a assinatura.

**Regras (válidas sempre).**

- Nunca colocar chave privada no repositório, em issue, em log, em `.scratch/` ou em linha de comando (use entrada
  padrão ou arquivo de modo restrito).
- **Backup offline** das duas privadas, em mídia criptografada e em pelo menos dois locais. **Pendência do mantenedor**
  (ticket 02): copiar as duas privadas para o backup e conferir que a reserva saiu do disco de trabalho. Até concluir,
  a perda é um risco aberto.
- Preferir chaves protegidas por senha, com a senha guardada à parte.

**Se perder ou vazar a chave primária** (a reserva está intacta). Proposta, ainda não ensaiada:

1. Gerar um novo par.
2. Assinar **à mão, offline, com a reserva** o manifesto de uma versão nova cujo app embute `[reserva, nova]` em
   `PUBLIC_KEYS`. Os clientes atuais conhecem `[primária, reserva]`, então aceitam essa assinatura e passam a conhecer
   a nova chave.
3. Trocar o segredo `UPDATER_SIGNING_KEY` pela nova privada e revogar o antigo.
4. Quando a maioria já migrou, gerar uma reserva nova e embuti-la em outra versão (`[nova, reserva nova]`), assinada
   pela nova primária.

**Se perder a reserva** (a primária está intacta): gerar uma nova reserva e embuti-la numa versão comum, assinada pela
primária (`[primária, reserva nova]`); guardar a privada nova offline.

**Se perder as duas:** nenhum cliente já instalado consegue validar um manifesto novo. O updater das versões instaladas
fica inutilizado e todos precisam instalar à mão uma versão que embuta chaves novas. Por isso o backup é obrigatório.

Para trocar chaves é preciso mudar `PUBLIC_KEY_PRIMARY` e `PUBLIC_KEY_RESERVE` em `crates/updater/src/constants.rs`.

## Política de compatibilidade

O que o código faz hoje com os arquivos do usuário, em `session/` e `settings.rs`:

| Arquivo | Leitura | Escrita | Consequência entre versões |
|---|---|---|---|
| `session.json` | `serde` com `#[serde(default)]`, sem `deny_unknown_fields`: campo desconhecido é ignorado e campo ausente toma o padrão | regrava a estrutura inteira, com `version: 1` fixo | versão nova lê sessão antiga sem problema; versão antiga lê a sessão da nova ignorando o que não conhece, mas **ao salvar descarta os campos novos** |
| `settings.txt` (`chave=valor`) | chave desconhecida é ignorada; valor fora da faixa volta ao padrão | regrava só as chaves que conhece | mesma lógica: quem volta à versão antiga perde as chaves novas na primeira gravação (por exemplo, `auto_update` volta ao padrão ligado ao reabrir a versão nova) |
| `<arquivo>.dbml.layout.json` | — | as gravações de posições e arestas preservam as outras chaves (há testes) | seguro entre versões |
| `update-notice.txt` | só vale se a versão gravada for a em execução; é apagado ao ler | gravado só depois de instalar com sucesso | um aviso antigo nunca reaparece |

Arquivo ilegível (JSON inválido, erro de leitura) é **copiado para `<nome>.bak`**, os padrões são usados e o app avisa
na janela; nada é apagado calado.

Política adotada, a partir do comportamento acima:

- **Para frente (atualizar):** suportado. A versão nova precisa ler o que a antiga gravou. Campo novo em
  `session.json` ou `settings.txt` deve ser **opcional, com padrão**; renomear ou mudar o tipo de um campo existente
  exige leitura do formato antigo.
- **Para trás (voltar à versão antiga):** sem garantia formal, mas tolerante na prática: nada trava, e o pior caso é
  perder preferências ou campos novos da sessão. O updater nunca rebaixa; voltar exige instalar o instalador antigo à
  mão. Quem faz isso deve guardar uma cópia da pasta de configuração antes.
- **Lacunas** (não definidas no código): o campo `version` da sessão é sempre gravado como `1` e **nunca é lido**, então
  não há migração por versão; não há testes de compatibilidade entre versões do app; a regra "campo novo é sempre
  opcional" não é imposta por teste; o formato da pasta `<config>/recovery/` entre versões não foi verificado.

## Se o relançamento falhar

A versão nova **já está instalada** quando o relançamento falha. Abra o app de novo pelo menu de aplicativos, Dock ou
Menu Iniciar.

- **Windows.** Se o helper falha, ele desfaz tudo e o app anterior segue utilizável; a caixa de erro diz "A atualização
  falhou e a versão anterior foi restaurada. Abra o DB Modeling novamente." Se `dbml run` estava aberto, feche-o e
  reinicie o app. Se a mensagem disser que não foi possível restaurar tudo, **reinstale** com o instalador mais recente.
  O log fica em `{app}\tools\auto_update_helper.log`. Sem `tools\auto_update_helper.exe` (build de desenvolvimento), o
  app mostra "Falha ao reiniciar" e segue aberto.
- **macOS e Linux.** Se o processo curto de relançamento nem inicia, o app segue aberto e mostra "Falha ao reiniciar.
  Abra o app novamente". Se o app saiu e o processo curto não abriu o novo (ou o app antigo não saiu em 30 s), nada
  mais é aberto: o aviso "A versão nova já está instalada. Abra o DB Modeling novamente pelo menu de aplicativos." vai
  para `stderr` e para o log. No Linux do tarball também serve `~/.local/bin/db-modeling`.
- **Se o app não abre depois de uma atualização interrompida** (macOS: `rsync` morto no meio; Windows: falha parcial):
  reinstale pelo `.dmg`/`.pkg` (macOS), pelo instalador (Windows) ou por `scripts/install.sh` ou pelo tarball (Linux).
  Suas pastas de configuração e sessão não são tocadas.

## Notas de release da 0.4.0

Texto para colar nas notas da Release `v0.4.0`:

> **Primeira versão com atualização automática.** A partir da 0.4.0, o App Desktop procura versões novas ao abrir e a
> cada hora, baixa e instala sozinho, e mostra **Reiniciar para atualizar** na barra de título. Quem está na **0.3.x
> precisa instalar à mão uma vez** (instalador da Release ou `scripts/install.sh`): a 0.3.x não sabe se atualizar. O
> app não envia telemetria: só o número de versão, no `User-Agent`, vai ao GitHub. Para desligar: Configurações → **Atualizar
> automaticamente**. No Linux, a instalação de usuário (`~/.local`, pelo `install.sh` sem `sudo`) se atualiza sozinha;
> instalações por `.deb`/`.rpm` continuam sendo atualizadas por `apt`/`dnf`. No macOS, só Apple Silicon.

## Notas de release da versão com atualização pelo `.pkg` no macOS

Texto para colar nas notas da Release:

> **macOS: a instalação pelo `.pkg` e pelo `install.sh` agora se atualiza pelo app.** Quando sai versão nova, o app
> baixa e mostra **Instalar atualização (pede a senha)**; a senha de administrador é pedida só quando você clica, como
> no Linux e no Windows. Quem está na **0.9.0 ou anterior** instalada pelo `.pkg` precisa atualizar à mão **uma vez**
> (rodar o `install.sh` de novo ou instalar o `.pkg` desta release): essas versões não sabem se atualizar pelo pacote.
> Mac Intel continua sem build, e o `install.sh` agora avisa em vez de instalar.

## Limitações conhecidas

- **macOS Intel fora**: a release só gera `arm64`; a plataforma `macos-x86_64` não existe no manifesto. O
  `install.sh` recusa Mac Intel (`sysctl hw.optional.arm64`, que não se engana com terminal sob Rosetta).
- **macOS sem Developer ID**: sem os segredos, a release sai com assinatura ad-hoc (completa, com selo dos recursos).
  O Gatekeeper ainda avisa sobre `.dmg`/`.pkg` baixados pelo navegador (o `install.sh` usa `curl`, sem quarentena).
  A identidade ad-hoc muda a cada build, então o Keychain (Conexões Salvas) e o TCC podem pedir permissão de novo a
  cada versão. Também sem hardened runtime: um malware do usuário pode imitar o diálogo de senha ou injetar código no
  app; isso não piora o cenário, porque esse malware já roda como o usuário.
- **macOS, TCC "App Management"** (13+): não verificado se bloqueia o app ad-hoc de reescrever o próprio bundle no
  caminho do `.dmg`. O caminho do `.pkg` não é afetado (quem escreve é o PackageKit).
- **Logs no macOS** ficam em `~/.config/db-modeling/logs/`, não em `~/Library/Logs`.
- **Windows ARM e Linux ARM fora.** Só `windows-x86_64`, `macos-aarch64` e `linux-x86_64`.
- **`.deb` e `.rpm` não se atualizam sozinhos**; só mostram a explicação. Use `apt` ou `dnf`.
- **Linux só atualiza a instalação em `<prefixo>/db-modeling.app`** (tarball), com `tar` e `rsync` instalados. Build
  de desenvolvimento e `/usr/bin` ficam "indisponíveis".
- **`rsync` interrompido no macOS** pode deixar o bundle inconsistente (e o selo do `codesign` inválido); não há
  rollback. É o mesmo risco do Zed, aceito no ADR; a saída é reinstalar.
- **Windows por máquina** (`%ProgramFiles%`) ou sem escrita: só a explicação, sem UAC.
- **Windows pela Microsoft Store** (MSIX): só a explicação; a atualização chega pela Store. O job `publish-msstore` do
  `release.yml` envia o MSIX de cada tag estável ao Partner Center (segredos `MSSTORE_*`), e a Store certifica antes de
  publicar.
- **A CLI `dbml` vem no pacote do Desktop e se atualiza com ele**: Windows (`dbml.exe` ao lado do app, trocado
  pelo helper; se estiver em uso por `dbml run`, a atualização falha de forma limpa), macOS (`Contents/MacOS/dbml`;
  `/usr/local/bin/dbml` do `.pkg` é symlink para ele), Linux tarball (`bin/dbml` + symlink `~/.local/bin/dbml`, criado
  pelo `install.sh` e, se faltar, pelo próprio updater) e `.deb`/`.rpm` (`/usr/bin/dbml`). Instalações macOS feitas
  por um `.pkg` antigo têm em `/usr/local/bin/dbml` uma cópia que não acompanha o app: reinstalar o `.pkg` novo uma
  vez (ou `sudo ln -sf "/Applications/DB Modeling.app/Contents/MacOS/dbml" /usr/local/bin/dbml`).
- **Pré-release fora**: `releases/latest/download` não enxerga pré-lançamentos; só existe o canal `stable`, sem
  seletor.
- **Sem proteção contra replay/freeze** do manifesto (sem `expires`).
- **`ETag` só em memória**: a primeira consulta de cada sessão não é condicional.
- **Proxy:** só `HTTPS_PROXY`/`https_proxy`.
- **Windows e macOS não foram testados** (veja [Testes manuais pendentes](#testes-manuais-pendentes)).
- **Leitores de tela:** o GPUI fixado não tem região viva nem árvore de acessibilidade do sistema; o controle expõe
  `role` e rótulo, mas o anúncio das mudanças depende do leitor.

## Arquivos e crates

| Peça | Onde | O que faz |
|---|---|---|
| **`updater`** (crate pura) | `crates/updater/` | Manifesto, plataforma, política e razão de desativação, verificação (SHA-256 e minisign), máquina de estados, agendamento, trava e a trait `Transport`. Sem GPUI nem rede concreta; constantes em `constants.rs`. |
| **`updater-net`** (rede) | `crates/updater-net/` | `ureq` + `rustls`, política de URL, diretório privado, `ETag`, download com limites e a rodada completa (`run_round`). Gancho de teste só em debug/`harness`. |
| **`auto-update-helper`** (só Windows) | `crates/auto-update-helper/` | Troca de arquivos com jobs `apply`/`rollback`, recuperação de restos, janela "Atualizando…". Binário `auto_update_helper.exe`. |
| Controlador e UI | `crates/app/src/auto_update/`, `updater_ui.rs`, `shell/updates.rs`, `update_notice.rs`, `relaunch.rs`, `update_install.rs` | Thread do updater, visão da title bar, aviso pós-reinício, relançamento e o ponto de plug dos instaladores. |
| Instalador Windows | `crates/app/src/install_windows.rs` + `scripts/windows/installer.iss` | Roda o Inno em `/update=true`, reconcilia restos, chama o helper. |
| Instalador macOS | `crates/app/src/install_macos/` | `hdiutil`, `codesign`/Team ID e `rsync`. |
| Instalador Linux | `crates/app/src/install_linux/`, `scripts/build-linux-tarball.sh`, `scripts/install.sh` | `tar` + `rsync` no prefixo do usuário; o `install.sh` instala o tarball por padrão (sem `sudo`) e `--system` instala `.deb`/`.rpm`. |
| Migração dos pacotes | `scripts/migrate-package.sh` | Roda uma vez em quem tem `.deb`/`.rpm` da v0.4.0: baixa o pacote novo, confere o sha256 e instala por cima. |
| Preferência | `crates/app/src/settings.rs` (`auto_update`) | Interruptor persistido. |
| Release | `.github/workflows/release.yml`, `ci.yml` | Gera o tarball, assina o helper e o instalador e, no job `publish`, gera, assina e confere `latest.json`/`latest.json.sig` numa Release rascunho antes de publicar (`scripts/{generate,sign,verify}-update-manifest.sh`). **Nunca rodou no Actions.** |

## Dependências novas

Versões exatas lidas do `Cargo.toml` da raiz (`=`), conferidas contra o `Cargo.lock`. Licenças lidas do `Cargo.toml`
de cada crate no registro local do Cargo.

| Crate | Versão | Usada em | Licença (SPDX) |
|---|---|---|---|
| `ureq` (`default-features = false`, feature `rustls`) | `=3.5.2` | `updater-net` | MIT OR Apache-2.0 |
| `rustls-native-certs` | `=0.8.5` | `updater-net` | Apache-2.0 OR ISC OR MIT |
| `url` | `=2.5.9` | `updater-net` | MIT OR Apache-2.0 |
| `fs4` (`default-features = false`, feature `sync`) | `=1.1.0` | `updater-net` (espaço livre em disco) | MIT OR Apache-2.0 |
| `minisign-verify` | `=0.3.0` | `updater` | MIT |
| `windows-sys` | `=0.61.2` | `updater-net` e `auto-update-helper`, só no Windows | MIT OR Apache-2.0 |
| `semver` | `=1.0.28` | `updater`, `updater-net` | MIT OR Apache-2.0 |
| `sha2` | `=0.11.1` | `updater` | MIT OR Apache-2.0 |
| `minisign` (só testes) | `=0.10.0` | `updater-net` (dev) | MIT |

O ticket citava o crate `windows`; a implementação usa **`windows-sys`**.

**Transitivas principais conferidas** (todas com licença na lista de `deny.toml`): `rustls` 0.23.46 (Apache-2.0 OR ISC
OR MIT), `rustls-webpki` 0.103.16 (ISC), `rustls-pki-types` 1.15.1 e `ureq-proto` 0.7.1 (MIT OR Apache-2.0),
`webpki-roots` 1.0.11 (CDLA-Permissive-2.0), `utf8-zero` 0.8.1 (MIT OR Apache-2.0); e, por `minisign` (testes),
`ct-codecs` (MIT), `scrypt`, `pbkdf2` (MIT OR Apache-2.0), `rpassword` e `rtoolbox` (Apache-2.0).

**`cargo deny`:** **não está instalado nesta máquina e não foi executado.** A conferência acima foi manual: toda licença
listada está entre as aceitas em `deny.toml` (`Apache-2.0`, `MIT`, `ISC`, `CDLA-Permissive-2.0`). Não foi verificado
`cargo deny check advisories`, `bans` nem `sources`. Rodar `cargo deny check` no CI (`security.yml`) é o veredito. O
`deny.toml` **não foi alterado** e a troca de licença do projeto para Apache-2.0 ainda não foi feita: o workspace
declara `Apache-2.0` (as crates do workspace são ignoradas por `private = { ignore = true }`).

## Testes manuais pendentes

O código de `cfg(windows)` e de `cfg(target_os = "macos")` **nunca compilou nem rodou** no ambiente de desenvolvimento
(Fedora). **Windows e macOS ainda não foram testados** e tudo abaixo é "não verificado" até alguém rodar. No Linux, a
lógica e os instaladores têm testes automatizados (com `tar` e `rsync` reais), mas a matriz manual em Ubuntu e Fedora
também está pendente. O ticket 10 registra executor e data de cada item.

### Windows 10 e 11 (instalação por usuário)

1. `cargo test -p auto-update-helper` e `cargo clippy --workspace --all-targets -- -D warnings` no Windows (é a
   primeira compilação do `win.rs` e do `install_windows.rs`).
2. Instalar a versão N, publicar a N+1, esperar o app mostrar "Reiniciar para atualizar" e clicar: o app reabre na
   versão nova com a sessão restaurada.
3. Repetir só fechando o app (gancho `--launch false`): `{app}\updates`, `install` e `old` somem, ou sobra só o `old`
   com o helper antigo, que a próxima abertura limpa.
4. Com `dbml run` aberto: mensagem de `dbml.exe` em uso, rollback e app anterior intacto. Fechar o `dbml` e tentar de
   novo.
5. `kill` no `auto_update_helper` no meio e depois no Inno: a próxima abertura mostra "Reiniciar para atualizar" ou
   limpa os restos, sem perder o app.
6. Adicionar/Remover programas: `DisplayVersion` novo. `PATH` e associação `.dbml` intactos. O desinstalador remove
   tudo, inclusive `tools\`.
7. Instalação em `Program Files`: só a explicação, sem UAC.
8. Janela "Atualizando…" visível e legível, em pt-BR e en.
9. Conferir `tools\auto_update_helper.log`.
10. Helper ausente (build de dev): "Reiniciar" mostra "Falha ao reiniciar" e o app segue aberto.
11. Registrar o resultado do Restart Manager com o app GPUI (primeira vez que roda).
12. SignPath: o helper solto precisa ser aceito pela configuração de artefato; se não, criar
    `artifact-configuration-slug`.
13. ACL do diretório de download (`updater-net`, SDDL `D:P(A;OICI;FA;;;OW)(A;OICI;FA;;;SY)`): conferir com `icacls`.
14. Arquivo `dbml.exe` somente leitura: a checagem "em uso" dá falso positivo; confirmar o comportamento.
15. Depois do update, `dbml --version` num terminal novo mostra a versão N+1 (o `PATH` do usuário aponta para `{app}`).

### macOS Apple Silicon

1. Build assinado em `/Applications`: atualizar, conferir `codesign --verify --deep --strict "/Applications/DB Modeling.app"`
   e `spctl -a -vv`, e ver se o Dock e a sessão voltam após o relançamento.
2. Build sem assinatura (manifesto sem `team_id`): atualiza sem chamar `codesign`.
3. Team ID forjado no manifesto: recusa, o app não muda e `hdiutil info` não lista o volume.
4. App rodando a partir do `.dmg` (App Translocation) ou com bundle sem escrita: só a explicação, sem download nem
   montagem.
5. `kill -9` no `rsync` no meio da cópia: ver se o app abre e se o `codesign` ainda passa (risco aceito, igual ao Zed).
6. Depois de qualquer falha, `hdiutil info` não mostra volume montado e não sobra `db-modeling-update-*` em `~/Library/Caches/db-modeling/updates`.
7. Formato real da saída de `hdiutil attach -plist`, `codesign -dv` e `rsync`; a flag `-readonly` do `attach`; o spawn
   direto do executável no relançamento.
8. Compilar `cargo clippy -p app --all-targets -- -D warnings` no macOS (primeira vez que `install_macos/` roda com
   `cfg(macos)`).
9. Instalado pelo `.pkg` (bundle `root:wheel`, `pkgutil --file-info` com `com.dbmodeling.app`), com uma release de
   teste maior:
   - a verificação automática baixa o `.pkg` e mostra "pronta: instalar (pede a senha)", **sem** diálogo de senha;
   - instalar pelo controle e pela command palette: diálogo nativo com "DB Modeling quer instalar a versão X",
     controle em "Aguardando a senha…", depois "Reiniciar"; `pkgutil --pkg-info` na versão nova, bundle ainda do
     `root`, `dbml --version` novo;
   - cancelar a senha: "Atualização cancelada", volta a "pronta" e o diálogo não reaparece sozinho;
   - fechar o app com o diálogo aberto: nada é instalado e não sobra `osascript`;
   - trocar o `.pkg` do cache com o diálogo aberto: falha (saída 10) sem instalar;
   - abrir o app pelo terminal com `PATH`/`PERL5OPT` alterados e um `installer` falso em `~/.local/bin`: o shell
     elevado não os usa;
   - com uma cópia do app em `~/Downloads`: só `/Applications` muda;
   - usuário padrão (sem admin): o diálogo pede um admin e a atualização conclui;
   - atualização desativada com versões antigas (> 24 h) no cache: elas somem na abertura.
10. Bundle `root:admin 775` (grupo gravável, dono `root`) em `/Applications`: mostra a mensagem de instalação
    gerenciada e não baixa nada (o `access(2)` passa pelo grupo, mas o dono não é o usuário).
11. Limite conhecido: o TCC "App Management" (macOS 13+) pode negar a escrita no bundle sem que a sonda perceba.
    Conferir que a falha fica registrada em `~/.config/db-modeling/logs/db-modeling.log` e que a UI mostra
    "Update failed".
12. Depois do update, `dbml --version` mostra a versão N+1; `ls -l /usr/local/bin/dbml` mostra um **symlink** para
    `/Applications/DB Modeling.app/Contents/MacOS/dbml`. Instalar o `.pkg` novo por cima de um `.pkg` antigo (que
    copiava o `dbml`): o preinstall troca a cópia pelo symlink.

### Linux (Ubuntu 22.04/24.04 e Fedora 40/41)

1. `./scripts/install.sh`: o ícone aparece no menu, `db-modeling` abre pelo atalho e o tipo MIME `.dbml` está associado.
2. Instalar a v1, publicar a v2 e conferir "Reiniciar para atualizar", o reinício e a notificação "Atualizado para X".
3. Instalar o `.deb`/`.rpm`: o app mostra a explicação e não faz tráfego de rede.
4. `--system` e depois `./scripts/install.sh --uninstall --system`.
5. App sem `rsync` instalado e com prefixo de outro dono: "Falha ao atualizar".
6. O binário do tarball roda nas duas famílias (bibliotecas de sistema).
7. O passo novo do `release.yml` (tarball) no runner real.
8. `.deb`: construir com `dpkg-deb` (não existe na máquina de desenvolvimento) e conferir que
   `/usr/lib/db-modeling/update-explanation` **não** está no pacote; instalar um `.deb`/`.rpm` antigo e atualizar pelo
   app (ou por `scripts/migrate-package.sh`) com `pkexec` real.
9. Rodar `shellcheck` nos scripts (não estava instalado).
10. Tarball: `tar -tzf dist/db-modeling-linux-x86_64.tar.gz` lista `db-modeling.app/bin/dbml`. Depois do
    `install.sh` e depois de cada update (inclusive partindo de uma instalação antiga sem o link),
    `readlink ~/.local/bin/dbml` aponta para `~/.local/db-modeling.app/bin/dbml` e `dbml --version` mostra a versão
    N+1. Um `~/.local/bin/dbml` do usuário (arquivo comum) não é sobrescrito.
11. `.deb`/`.rpm`: `dpkg -L db-modeling` / `rpm -ql db-modeling` listam `/usr/bin/dbml`; depois do self-update
    (`pkexec`), `dbml --version` mostra a versão N+1.

### Ensaio de rollout (ticket 10)

A primeira release com updater sai como Release **rascunho**; testar a cadeia 0.3.x → 0.4.0 → 0.4.1 numa máquina real
por plataforma antes de publicar.

## Lacunas entre o spec e o código

Conferidas na leitura do código em 2026-11-23. O spec é `.scratch/auto-update-desktop/spec.md`.

1. ~~**Privacidade: SO e arquitetura não saem.**~~ Resolvido: o código envia só `User-Agent: db-modeling-updater/<versão>`, e a doc-string de `USER_AGENT_PREFIX` e o `spec.md` foram alinhados a isso.
2. **Sem atalho de teclado próprio.** O spec (seção 3) diz "toda ação tem atalho e entrada na command palette".
   `CheckForUpdates`, `RestartToUpdate` e `ToggleAutoUpdate` têm entrada na paleta e (a primeira) no menu, mas
   `binding` vazio no catálogo. O princípio do projeto ("acessível por teclado") é atendido pela paleta e pelo foco,
   mas não há atalho direto.
3. **`deny.toml` e licença:** o ticket 09 prevê `cargo deny` limpo e a troca para Apache-2.0; `cargo deny` não roda
   aqui e a troca de licença não foi feita (veja [Dependências novas](#dependências-novas)).
4. **Compatibilidade de dados sem versão lida nem testes** (veja a [política](#política-de-compatibilidade)).
5. **Proteção contra freeze/replay (`expires`)** continua fora da v1, como o ADR já registra.
